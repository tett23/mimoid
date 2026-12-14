//! CST -> `FrontendCoreModule` lowering for Idris 2 via `libpeghs` (`Idris2.hpeg`).

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, float_lit, if_else,
    int, let_in, make_con, make_mimoid_entry, make_module, prim, rt_println, simple_fn, str_lit,
    unescape_string, unit, var,
};
use mimoid_lang_common::names::{ModuleInterface, NameEnv};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unsupported_declaration};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

const IDRIS2_GRAMMAR: &str = include_str!("../grammar/Idris2.hpeg");
const IDRIS2_TRIVIA: &[&str] = &["Ws", "Comment", "DocCommentTok"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NOTHING: u32 = 102;
const TAG_JUST: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;
const TAG_LEFT: u32 = 107;
const TAG_RIGHT: u32 = 108;
const TAG_SM_NODE: u32 = 109;

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(IDRIS2_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Idris2 grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, IDRIS2_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The Idris 2 frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse,
    collect_interface,
    compile_source,
    dump_cst,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, IDRIS2_TRIVIA)?.cst)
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
    path: &Path,
    cst: &CstNode,
    _input_index: usize,
    is_entry: bool,
    _env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let mod_stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Main");
    let mut ctx = LowerCtx::new(clean_sym(mod_stem));
    ctx.lower_program(cst, is_entry)?;
    Ok(make_module("idris2", ctx.ctors, ctx.funcs))
}

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        arity: usize,
        ret_float: bool,
    },
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_str: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_str: false,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct FnSig {
    param_is_float: Vec<bool>,
    ret_is_float: bool,
    is_grammar: bool,
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    fn_sigs: BTreeMap<String, FnSig>,
    /// Top-level fns: `raw -> (sym, arity, is_pub)`
    mod_fns: BTreeMap<String, (String, usize, bool)>,
    eta_cache: BTreeMap<String, String>,
    rt_emitted: BTreeSet<String>,
    mod_name: String,
    in_grammar: bool,
    entry_target: Option<String>,
}

impl LowerCtx {
    fn new(mod_name: String) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("Cons", TAG_CONS, 2);
        ctors.register_fixed("Nothing", TAG_NOTHING, 0);
        ctors.register_fixed("Just", TAG_JUST, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);
        ctors.register_fixed("Left", TAG_LEFT, 1);
        ctors.register_fixed("Right", TAG_RIGHT, 1);
        ctors.register_fixed("_SMNode", TAG_SM_NODE, 4);

        let mut known_ctors = BTreeMap::new();
        known_ctors.insert("Nothing".to_owned(), ("Nothing".to_owned(), TAG_NOTHING, 0));
        known_ctors.insert("Just".to_owned(), ("Just".to_owned(), TAG_JUST, 1));
        known_ctors.insert("Left".to_owned(), ("Left".to_owned(), TAG_LEFT, 1));
        known_ctors.insert("Right".to_owned(), ("Right".to_owned(), TAG_RIGHT, 1));

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::default(),
            known_ctors,
            fn_sigs: BTreeMap::new(),
            mod_fns: BTreeMap::new(),
            eta_cache: BTreeMap::new(),
            rt_emitted: BTreeSet::new(),
            mod_name,
            in_grammar: false,
            entry_target: None,
        }
    }

    fn lower_program(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        if let Some(hdr) = root.child_rule("ProgHdr")
            && let Some(nid) = hdr.child_rule("NamespaceId")
        {
            self.mod_name = clean_sym(&nid.collect_text());
        }
        let Some(blk) = root.child_rule("Block") else {
            return Ok(());
        };
        let top_decls = collect_top_decls_flattened(blk)?;

        // Pass 1: register ADTs and function type signatures + arities.
        for td in &top_decls {
            if let Some(dd) = td.child_rule("DataDecl") {
                self.register_data_decl(dd);
            } else if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = parse_fn_sig(tyd.child_rule("TypeExpr"));
                let is_pub = !lc.child_rules("VisOption").is_empty()
                    || lc
                        .child_rules("VisOpt")
                        .iter()
                        .any(|v| v.child_rule("VisOption").is_some());
                for nm in tyd.child_rules("Name") {
                    let raw = clean_idr_name(nm);
                    let sym = self.fn_sym(&raw, is_pub);
                    self.fn_sigs.insert(raw.clone(), sig.clone());
                    self.mod_fns
                        .insert(raw, (sym, sig.param_is_float.len(), is_pub));
                }
            } else if let Some(def) = td.child_rule("Definition")
                && let Some((raw, arity)) = clause_head_and_arity(def)
            {
                let sym = self.fn_sym(&raw, true);
                self.mod_fns.entry(raw).or_insert((sym, arity, true));
            }
        }

        // Group consecutive Definition clauses sharing head name.
        let mut idx = 0;
        while idx < top_decls.len() {
            if let Some(def) = top_decls[idx].child_rule("Definition")
                && let Some((head, _)) = clause_head_and_arity(def)
            {
                let mut group = vec![def];
                idx += 1;
                while idx < top_decls.len() {
                    if let Some(def2) = top_decls[idx].child_rule("Definition")
                        && clause_head_and_arity(def2).is_some_and(|(h2, _)| h2 == head)
                    {
                        group.push(def2);
                        idx += 1;
                    } else {
                        break;
                    }
                }
                self.lower_top_fn_group(&head, &group, is_entry)?;
                continue;
            }
            idx += 1;
        }

        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.push(make_mimoid_entry(target));
        }
        Ok(())
    }

    fn fn_sym(&self, raw: &str, is_pub: bool) -> String {
        if raw == "main" || !is_pub {
            clean_sym(&format!("{}__{raw}", self.mod_name))
        } else {
            clean_sym(raw)
        }
    }

    fn register_data_decl(&mut self, dd: &CstNode) {
        if let Some(body) = dd.child_rule("DataDeclBody") {
            if let Some(sd) = body.child_rule("SimpleData") {
                for sc in sd.child_rules("SimpleCon") {
                    if let Some(dcn) = sc.child_rule("DataConstructorName") {
                        let cname = dcn.collect_text().trim().to_owned();
                        let arity = sc.child_rules("ArgExpr").len();
                        let tag = self.ctors.get_or_register(&cname, arity);
                        self.known_ctors.insert(cname.clone(), (cname, tag, arity));
                    }
                }
            }
            if let Some(gd) = body.child_rule("GadtData") {
                for cd in gd.find_all("ConDecl") {
                    let arity = count_pi_args(cd.child_rule("TypeExpr"));
                    for dcn in cd.child_rules("DataConstructorName") {
                        let cname = dcn.collect_text().trim().to_owned();
                        let tag = self.ctors.get_or_register(&cname, arity);
                        self.known_ctors.insert(cname.clone(), (cname, tag, arity));
                    }
                }
            }
        }
    }

    fn lower_top_fn_group(
        &mut self,
        head: &str,
        clauses: &[&CstNode],
        is_entry: bool,
    ) -> Result<(), String> {
        let sig = self.fn_sigs.get(head).cloned().unwrap_or_default();
        let (sym, _, _) = self
            .mod_fns
            .get(head)
            .cloned()
            .unwrap_or_else(|| (self.fn_sym(head, true), 0, true));

        let arity = clauses
            .first()
            .and_then(|c| clause_head_and_arity(c))
            .map(|(_, a)| a)
            .unwrap_or(0);

        let mut pvars = Vec::with_capacity(arity);
        let mut scope = BTreeSet::new();
        for i in 0..arity {
            let pv = self.fresh.fresh(&format!("_{}_p{i}", clean_sym(head)));
            scope.insert(pv.clone());
            pvars.push(pv);
        }

        let prev_grammar = self.in_grammar;
        self.in_grammar = sig.is_grammar;
        let body = self.lower_clause_list(
            clauses,
            &pvars,
            &sig.param_is_float,
            &BTreeMap::new(),
            &scope,
        )?;
        self.in_grammar = prev_grammar;

        if is_entry && head == "main" && pvars.is_empty() {
            self.entry_target = Some(sym.clone());
        }
        self.funcs.push(simple_fn(sym, true, pvars, body));
        Ok(())
    }

    fn lower_clause_list(
        &mut self,
        clauses: &[&CstNode],
        pvars: &[String],
        param_is_float: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        // Fast path: 1 clause where all args are plain variables / wildcards.
        let mut parsed_clauses = Vec::with_capacity(clauses.len());
        for cl in clauses {
            let ca = cl.child_rule("ClauseAt").unwrap();
            let rhs = ca.child_rule("ParseRHS").unwrap();
            let pats = self.extract_clause_arg_pats(ca)?;
            parsed_clauses.push((pats, rhs));
        }

        if parsed_clauses.len() == 1
            && parsed_clauses[0]
                .0
                .iter()
                .all(|p| matches!(p, Pat::Var(_) | Pat::Wild))
        {
            let mut env2 = outer_env.clone();
            for (idx, (pat, pv)) in parsed_clauses[0].0.iter().zip(pvars.iter()).enumerate() {
                if let Pat::Var(raw) = pat {
                    let is_flt = param_is_float.get(idx).copied().unwrap_or(false);
                    env2.insert(
                        raw.clone(),
                        Binding::Val {
                            var: pv.clone(),
                            is_float: is_flt,
                        },
                    );
                }
            }
            return self.lower_parse_rhs(parsed_clauses[0].1, &env2, scope);
        }

        if pvars.is_empty() {
            return self.lower_parse_rhs(parsed_clauses[0].1, outer_env, scope);
        }

        // General multi-clause lowering via tuple + compile_pat_arms.
        let (scrut_expr, sv, s2) = if pvars.len() == 1 {
            (var(&pvars[0]), pvars[0].clone(), scope.clone())
        } else {
            let tv = self.fresh.fresh("_args");
            let mut s = scope.clone();
            s.insert(tv.clone());
            let tuple_e = self.build_tuple_expr(pvars.iter().map(var).collect());
            (tuple_e, tv, s)
        };

        let arm_funcs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut arms: Vec<PatArm<'static>> = Vec::with_capacity(parsed_clauses.len());
        for (pats, rhs) in parsed_clauses {
            let mut float_vars = BTreeSet::new();
            for (idx, p) in pats.iter().enumerate() {
                if param_is_float.get(idx).copied().unwrap_or(false)
                    && let Pat::Var(raw) = p
                {
                    float_vars.insert(raw.clone());
                }
            }
            let combined_pat = if pats.len() == 1 {
                pats.into_iter().next().unwrap()
            } else {
                self.build_tuple_pat(pats)
            };
            let rhs_c = rhs.clone();
            let oe = outer_env.clone();
            let pfloat = param_is_float.to_vec();
            let ct_s = self.ctors.clone();
            let kc_s = self.known_ctors.clone();
            let fs_s = self.fn_sigs.clone();
            let mf_s = self.mod_fns.clone();
            let mn_s = self.mod_name.clone();
            let ig_s = self.in_grammar;
            let af = arm_funcs.clone();

            arms.push((
                combined_pat,
                None,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = LowerCtx {
                        ctors: ct_s,
                        funcs: Vec::new(),
                        fresh: fr.clone(),
                        known_ctors: kc_s,
                        fn_sigs: fs_s,
                        mod_fns: mf_s,
                        eta_cache: BTreeMap::new(),
                        rt_emitted: BTreeSet::new(),
                        mod_name: mn_s,
                        in_grammar: ig_s,
                        entry_target: None,
                    };
                    let mut env2 = oe;
                    let _ = &pfloat;
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: float_vars.contains(k),
                            },
                        );
                    }
                    let e = sub
                        .lower_parse_rhs(&rhs_c, &env2, p_scope)
                        .unwrap_or_else(|_| unit());
                    *fr = sub.fresh;
                    af.borrow_mut().extend(sub.funcs);
                    e
                }),
            ));
        }

        let empty = BTreeMap::new();
        let compiled = compile_pat_arms(&sv, arms, &empty, &s2, &mut self.fresh);
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        if pvars.len() == 1 {
            Ok(compiled)
        } else {
            Ok(let_in(sv, scrut_expr, compiled))
        }
    }

    fn lower_parse_rhs(
        &mut self,
        rhs: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut env_after = env.clone();
        if let Some(wb) = rhs.child_rule("WhereBlock")
            && let Some(blk) = wb
                .child_rule("BlockAfter")
                .or_else(|| wb.find_first("Block"))
        {
            env_after = self.lower_local_decls_block(blk, &env_after, scope)?;
        }
        if let Some(te) = rhs.child_rule("TypeExpr") {
            return Ok(self.lower_type_expr(te, &env_after, scope)?.expr);
        }
        Ok(unit())
    }

    fn lower_local_decls_block(
        &mut self,
        blk: &CstNode,
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Binding>, String> {
        let mut env_after = outer_env.clone();
        let items = collect_top_decls_flattened(blk)?;
        let mut local_sigs: BTreeMap<String, FnSig> = BTreeMap::new();
        for it in &items {
            if let Some(lc) = it.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = parse_fn_sig(tyd.child_rule("TypeExpr"));
                for nm in tyd.child_rules("Name") {
                    local_sigs.insert(clean_idr_name(nm), sig.clone());
                }
            }
        }

        let mut i = 0;
        while i < items.len() {
            if let Some(def) = items[i].child_rule("Definition")
                && let Some((head, arity)) = clause_head_and_arity(def)
            {
                let mut group = vec![def];
                i += 1;
                while i < items.len() {
                    if let Some(def2) = items[i].child_rule("Definition")
                        && clause_head_and_arity(def2).is_some_and(|(h, _)| h == head)
                    {
                        group.push(def2);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let sig = local_sigs.get(&head).cloned().unwrap_or_default();
                let sym = self
                    .fresh
                    .fresh(&format!("{}__{}", self.mod_name, clean_sym(&head)));
                let pvars: Vec<String> = (0..arity)
                    .map(|k| self.fresh.fresh(&format!("_{}_a{k}", clean_sym(&head))))
                    .collect();
                let mut inner_scope = scope.clone();
                for pv in &pvars {
                    inner_scope.insert(pv.clone());
                }

                // Initial pass with caps = []
                env_after.insert(
                    head.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: Vec::new(),
                        arity,
                        ret_float: sig.ret_is_float,
                    },
                );
                let prev_g = self.in_grammar;
                self.in_grammar = sig.is_grammar;
                let tmp_body = self.lower_clause_list(
                    &group,
                    &pvars,
                    &sig.param_is_float,
                    &env_after,
                    &inner_scope,
                )?;
                let bound: BTreeSet<String> = pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &bound, &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    env_after.insert(
                        head.clone(),
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: caps.clone(),
                            arity,
                            ret_float: sig.ret_is_float,
                        },
                    );
                    self.lower_clause_list(
                        &group,
                        &pvars,
                        &sig.param_is_float,
                        &env_after,
                        &inner_scope,
                    )?
                };
                self.in_grammar = prev_g;

                let mut full_params = caps;
                full_params.extend(pvars);
                self.funcs
                    .push(simple_fn(sym, false, full_params, final_body));
                continue;
            }
            i += 1;
        }
        Ok(env_after)
    }

    fn lower_type_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(e) = node.child_rule("Expr") {
            return self.lower_expr(e, env, scope);
        }
        if let Some(b) = node.child_rule("Binder") {
            if let Some(lam) = b.child_rule("Lam") {
                return self.lower_lam(lam, env, scope);
            }
            if let Some(e) = b.find_first("Expr") {
                return self.lower_expr(e, env, scope);
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(l) = node.child_rule("Let") {
            return self.lower_let(l, env, scope);
        }
        if let Some(oe) = node.child_rule("OpExpr") {
            return self.lower_op_expr(oe, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_let(
        &mut self,
        l: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let nb = l.child_rule("NonEmptyBlock").unwrap();
        let body_te = l.child_rule("TypeExpr").unwrap();
        let lbs = nb.find_all("LetBlock");
        self.lower_let_blocks(&lbs, body_te, env, scope)
    }

    fn lower_let_blocks(
        &mut self,
        lbs: &[&CstNode],
        tail_te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut local_sigs = BTreeMap::new();
        for lb in lbs {
            if let Some(td) = lb.child_rule("TopDecl")
                && let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = parse_fn_sig(tyd.child_rule("TypeExpr"));
                for nm in tyd.child_rules("Name") {
                    local_sigs.insert(clean_idr_name(nm), sig.clone());
                }
            }
        }
        self.lower_let_blocks_with_sigs(lbs, &local_sigs, tail_te, env, scope)
    }

    fn lower_let_blocks_with_sigs(
        &mut self,
        lbs: &[&CstNode],
        local_sigs: &BTreeMap<String, FnSig>,
        tail_te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if lbs.is_empty() {
            return self.lower_type_expr(tail_te, env, scope);
        }
        let lb = lbs[0];
        let rest = &lbs[1..];
        if let Some(binder) = lb.child_rule("LetBinder") {
            let lhs_e = binder.child_rule("Expr").unwrap();
            let rhs_te = binder.child_rules("TypeExpr").into_iter().last().unwrap();
            if let Some((head, arg_names)) = extract_let_fn_head(lhs_e) {
                let mut env2 = self.lower_let_fn_binder(
                    &head,
                    &arg_names,
                    rhs_te,
                    local_sigs.get(&head),
                    env,
                    scope,
                )?;
                let _ = &mut env2;
                return self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, &env2, scope);
            }
            let rhs = self.lower_type_expr(rhs_te, env, scope)?;
            let raw = lhs_e.collect_text().trim().to_owned();
            if raw == "_" {
                let vn = self.fresh.fresh("_w");
                let tail =
                    self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, env, scope)?;
                return Ok(TypedExpr {
                    expr: let_in(vn, rhs.expr, tail.expr),
                    is_float: tail.is_float,
                    is_str: tail.is_str,
                });
            }
            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
            let mut env2 = env.clone();
            env2.insert(
                raw,
                Binding::Val {
                    var: vn.clone(),
                    is_float: rhs.is_float,
                },
            );
            let mut s2 = scope.clone();
            s2.insert(vn.clone());
            let tail = self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, &env2, &s2)?;
            return Ok(TypedExpr {
                expr: let_in(vn, rhs.expr, tail.expr),
                is_float: tail.is_float,
                is_str: tail.is_str,
            });
        }
        if lb.child_rule("TopDecl").is_some() {
            let env2 = self.lower_local_decls_block(lb, env, scope)?;
            return self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, &env2, scope);
        }
        self.lower_let_blocks_with_sigs(rest, local_sigs, tail_te, env, scope)
    }

    fn lower_let_fn_binder(
        &mut self,
        head: &str,
        arg_names: &[String],
        rhs_te: &CstNode,
        sig_opt: Option<&FnSig>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Binding>, String> {
        let sig = sig_opt.cloned().unwrap_or_default();
        let arity = arg_names.len();
        let sym = self
            .fresh
            .fresh(&format!("{}__{}", self.mod_name, clean_sym(head)));
        let pvars: Vec<String> = arg_names
            .iter()
            .enumerate()
            .map(|(k, a)| self.fresh.fresh(&format!("_{}_{k}", clean_sym(a))))
            .collect();
        let mut inner_scope = scope.clone();
        for pv in &pvars {
            inner_scope.insert(pv.clone());
        }
        let mut env_body = env.clone();
        for (idx, (an, pv)) in arg_names.iter().zip(pvars.iter()).enumerate() {
            if an != "_" {
                env_body.insert(
                    an.clone(),
                    Binding::Val {
                        var: pv.clone(),
                        is_float: sig.param_is_float.get(idx).copied().unwrap_or(false),
                    },
                );
            }
        }
        env_body.insert(
            head.to_owned(),
            Binding::LocalFn {
                sym: sym.clone(),
                caps: Vec::new(),
                arity,
                ret_float: sig.ret_is_float,
            },
        );
        let prev_g = self.in_grammar;
        self.in_grammar = sig.is_grammar;
        let tmp_body = self.lower_type_expr(rhs_te, &env_body, &inner_scope)?.expr;
        let bound: BTreeSet<String> = pvars.iter().cloned().collect();
        let mut fvs = BTreeSet::new();
        collect_free_vars(&tmp_body, &bound, &mut fvs);
        let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
        let final_body = if caps.is_empty() {
            tmp_body
        } else {
            env_body.insert(
                head.to_owned(),
                Binding::LocalFn {
                    sym: sym.clone(),
                    caps: caps.clone(),
                    arity,
                    ret_float: sig.ret_is_float,
                },
            );
            self.lower_type_expr(rhs_te, &env_body, &inner_scope)?.expr
        };
        self.in_grammar = prev_g;
        let mut full_params = caps.clone();
        full_params.extend(pvars);
        self.funcs
            .push(simple_fn(sym.clone(), false, full_params, final_body));
        let mut env_after = env.clone();
        env_after.insert(
            head.to_owned(),
            Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float: sig.ret_is_float,
            },
        );
        Ok(env_after)
    }

    fn lower_op_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(oeb) = oe.child_rule("OpExprBase") {
            let mut atoms = Vec::new();
            let mut ops = Vec::new();
            self.collect_op_chain(oeb, &mut atoms, &mut ops, env, scope)?;
            if ops.is_empty() {
                return Ok(atoms
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| TypedExpr::scalar(unit())));
            }
            let first = atoms.remove(0);
            let pairs: Vec<(String, TypedExpr)> = ops.into_iter().zip(atoms).collect();
            let mut pos = 0;
            return Ok(fold_infix(
                first,
                &pairs,
                1,
                &mut pos,
                &|op| match op {
                    "$" => (1, true),
                    "<|>" => (2, false),
                    "||" => (3, false),
                    "&&" => (4, false),
                    "==" | "/=" | "<" | "<=" | ">" | ">=" => (5, false),
                    "::" => (6, true),
                    "+" | "-" | "++" => (7, false),
                    "*" | "/" | "mod" | "`mod`" => (8, false),
                    _ => (6, false),
                },
                &mut |l, op, r| self.combine_idr_op(l, op, r),
            ));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn collect_op_chain(
        &mut self,
        oeb: &CstNode,
        atoms: &mut Vec<TypedExpr>,
        ops: &mut Vec<String>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<(), String> {
        let ae = oeb.child_rule("AppExpr").unwrap();
        atoms.push(self.lower_app_expr(ae, env, scope)?);
        if let Some(tail) = oeb.child_rule("OpTail") {
            if let Some(next_oeb) = tail.child_rule("OpExprBase") {
                ops.push("=".to_owned());
                self.collect_op_chain(next_oeb, atoms, ops, env, scope)?;
            } else if let Some(te) = tail.child_rule("TypeExpr") {
                ops.push("$".to_owned());
                atoms.push(self.lower_type_expr(te, env, scope)?);
            } else if let Some(iop) = tail.child_rule("IOperator")
                && let Some(e) = tail.child_rule("Expr")
            {
                let mut op_txt = iop.collect_text().trim().to_owned();
                if let Some(inner) = op_txt.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
                    op_txt = inner.to_owned();
                }
                ops.push(op_txt);
                if let Some(inner_oe) = e.child_rule("OpExpr")
                    && let Some(inner_oeb) = inner_oe.child_rule("OpExprBase")
                {
                    self.collect_op_chain(inner_oeb, atoms, ops, env, scope)?;
                } else {
                    atoms.push(self.lower_expr(e, env, scope)?);
                }
            }
        }
        Ok(())
    }

    fn combine_idr_op(&mut self, l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
        match op {
            "$" => TypedExpr::scalar(call_closure(l.expr, vec![r.expr])),
            "<|>" => {
                // Parser alternation: \toks => case p(toks) of Right res => Right res; Left _ => q(toks)
                let alt_fn = self.ensure_rt_alt();
                TypedExpr::scalar(app(alt_fn, vec![l.expr, r.expr]))
            }
            "::" => TypedExpr::scalar(make_con(TAG_CONS, "Cons", vec![l.expr, r.expr])),
            "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
            "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
            "++" => TypedExpr::text(prim(PrimOp::Append, vec![l.expr, r.expr])),
            "+" | "-" | "*" | "/" => {
                let is_f = l.is_float || r.is_float;
                let le = idr_promote_lit(l.expr, l.is_float, is_f);
                let re = idr_promote_lit(r.expr, r.is_float, is_f);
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
                    is_str: false,
                }
            }
            "mod" | "`mod`" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
            ".&." => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![l.expr, r.expr])),
            ".|." => TypedExpr::scalar(prim(PrimOp::BitOr, vec![l.expr, r.expr])),
            "xor" | "`xor`" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![l.expr, r.expr])),
            "shiftL" | "`shiftL`" => TypedExpr::scalar(prim(PrimOp::Shl, vec![l.expr, r.expr])),
            "shiftR" | "`shiftR`" => TypedExpr::scalar(prim(PrimOp::AShr, vec![l.expr, r.expr])),
            "==" | "/=" | "<" | "<=" | ">" | ">=" => {
                let is_f = l.is_float || r.is_float;
                let le = idr_promote_lit(l.expr, l.is_float, is_f);
                let re = idr_promote_lit(r.expr, r.is_float, is_f);
                let pop = match (op, is_f) {
                    ("==", true) => PrimOp::FEq,
                    ("/=", true) => PrimOp::FNe,
                    ("<", true) => PrimOp::FLt,
                    ("<=", true) => PrimOp::FLe,
                    (">", true) => PrimOp::FGt,
                    (">=", true) => PrimOp::FGe,
                    ("==", false) => PrimOp::Eq,
                    ("/=", false) => PrimOp::Ne,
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

    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(c) = ae.child_rule("Case") {
            return self.lower_case(c, env, scope);
        }
        if let Some(db) = ae.child_rule("DoBlock") {
            return self.lower_do_block(db, env, scope);
        }
        if let Some(lam) = ae.child_rule("Lam") {
            return self.lower_lam(lam, env, scope);
        }
        if let Some(ife) = ae.child_rule("If") {
            return self.lower_if(ife, env, scope);
        }
        if let Some(iop) = ae.child_rule("IOperator")
            && let Some(e) = ae.child_rule("Expr")
            && iop.collect_text().trim() == "-"
        {
            let v = self.lower_expr(e, env, scope)?;
            return Ok(if v.is_float {
                TypedExpr::float(prim(PrimOp::FNeg, vec![v.expr]))
            } else {
                TypedExpr::scalar(prim(PrimOp::Neg, vec![v.expr]))
            });
        }

        let Some(se) = ae.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let arg_nodes = ae.child_rules("ArgExpr");
        if arg_nodes.is_empty() {
            return self.lower_simple_expr(se, env, scope);
        }

        let head_name = se
            .child_rule("SimplerExpr")
            .and_then(|sre| sre.child_rule("Atom"))
            .and_then(|a| a.child_rule("Name"))
            .map(clean_idr_name);

        let mut args = Vec::new();
        for an in arg_nodes {
            if let Some(ase) = an.child_rule("SimpleExpr") {
                args.push(self.lower_simple_expr(ase, env, scope)?);
            } else if an.child_rule("BraceArgs").is_some() {
                // Skip `{to=Int}` implicit/named brace args in calls like `cast {to=Int} x`.
                continue;
            }
        }

        if let Some(raw) = head_name {
            return Ok(self.lower_idr_call(&raw, args, env));
        }
        let callee = self.lower_simple_expr(se, env, scope)?;
        Ok(TypedExpr::scalar(call_closure(
            callee.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    fn lower_idr_call(
        &mut self,
        raw: &str,
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
    ) -> TypedExpr {
        match raw {
            "putStrLn" if !args.is_empty() => {
                return TypedExpr::scalar(rt_println(
                    args.into_iter().next().unwrap().expr,
                    &mut self.fresh,
                ));
            }
            "putStr" if !args.is_empty() => {
                return TypedExpr::scalar(mimoid_lang_common::ir::rt_putstr(
                    args.into_iter().next().unwrap().expr,
                ));
            }
            "printLn" | "print" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                let s = if a.is_str {
                    a.expr
                } else {
                    prim(PrimOp::IntToStr, vec![a.expr])
                };
                if raw == "print" {
                    return TypedExpr::scalar(mimoid_lang_common::ir::rt_putstr(s));
                }
                return TypedExpr::scalar(rt_println(s, &mut self.fresh));
            }
            "show" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return TypedExpr::text(if a.is_str {
                    a.expr
                } else {
                    prim(PrimOp::IntToStr, vec![a.expr])
                });
            }
            "sqrt" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                let fe = idr_promote_lit(a.expr, a.is_float, true);
                return TypedExpr::float(prim(PrimOp::FSqrt, vec![fe]));
            }
            "abs" if !args.is_empty() => {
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
            "negate" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return if a.is_float {
                    TypedExpr::float(prim(PrimOp::FNeg, vec![a.expr]))
                } else {
                    TypedExpr::scalar(prim(PrimOp::Neg, vec![a.expr]))
                };
            }
            "length" if !args.is_empty() => {
                return TypedExpr::scalar(prim(
                    PrimOp::StrLen,
                    vec![args.into_iter().next().unwrap().expr],
                ));
            }
            "prim__strHead" if !args.is_empty() => {
                return TypedExpr::scalar(prim(
                    PrimOp::StrByteAt,
                    vec![args.into_iter().next().unwrap().expr, int(0)],
                ));
            }
            "strIndex" if args.len() >= 2 => {
                return TypedExpr::scalar(prim(
                    PrimOp::StrByteAt,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "shiftL" | "shiftR" | "xor" if args.len() >= 2 => {
                return self.combine_idr_op(args[0].clone(), raw, args[1].clone());
            }
            "cast" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                return TypedExpr::scalar(if a.is_float {
                    prim(PrimOp::FloatToInt, vec![a.expr])
                } else {
                    a.expr
                });
            }
            "the" if args.len() >= 2 => {
                return args.into_iter().nth(1).unwrap();
            }
            "pure" if !args.is_empty() => {
                let val = args.into_iter().next().unwrap();
                if self.in_grammar {
                    let st_v = self.fresh.fresh("_st");
                    let body = make_con(
                        TAG_RIGHT,
                        "Right",
                        vec![make_con(TAG_TUPLE2, "_Tuple2", vec![val.expr, var(&st_v)])],
                    );
                    return TypedExpr::scalar(self.lift_closure(
                        vec![st_v],
                        body,
                        &BTreeSet::new(),
                    ));
                }
                return val;
            }
            "ord" if !args.is_empty() => return args.into_iter().next().unwrap(),
            "isSpace" if !args.is_empty() => {
                let c = args.into_iter().next().unwrap().expr;
                let cv = self.fresh.fresh("_ch");
                return TypedExpr::scalar(let_in(
                    &cv,
                    c,
                    if_else(
                        prim(PrimOp::Eq, vec![var(&cv), int(32)]),
                        bool_lit(true),
                        if_else(
                            prim(PrimOp::Eq, vec![var(&cv), int(9)]),
                            bool_lit(true),
                            if_else(
                                prim(PrimOp::Eq, vec![var(&cv), int(10)]),
                                bool_lit(true),
                                prim(PrimOp::Eq, vec![var(&cv), int(13)]),
                            ),
                        ),
                    ),
                ));
            }
            "isDigit" if !args.is_empty() => {
                let c = args.into_iter().next().unwrap().expr;
                let cv = self.fresh.fresh("_dg");
                return TypedExpr::scalar(let_in(
                    &cv,
                    c,
                    if_else(
                        prim(PrimOp::Ge, vec![var(&cv), int(48)]),
                        prim(PrimOp::Le, vec![var(&cv), int(57)]),
                        bool_lit(false),
                    ),
                ));
            }
            "unpack" if !args.is_empty() => {
                let ufn = self.ensure_rt_unpack();
                return TypedExpr::scalar(app(
                    ufn,
                    vec![args.into_iter().next().unwrap().expr, int(0)],
                ));
            }
            "map" if args.len() == 2 => {
                let mfn = self.ensure_rt_map();
                return TypedExpr::scalar(app(
                    mfn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "insert" if args.len() == 3 => {
                let ifn = self.ensure_rt_sm_insert();
                return TypedExpr::scalar(app(
                    ifn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "foldl" if args.len() == 3 => {
                // Works for both SortedMap and List!
                let ffn = self.ensure_rt_foldl();
                return TypedExpr::scalar(app(
                    ffn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "newArray" if !args.is_empty() => {
                return TypedExpr::scalar(prim(
                    PrimOp::ArrayNew,
                    vec![args[0].expr.clone(), int(0)],
                ));
            }
            "writeArray" if args.len() >= 3 => {
                return TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "readArray" if args.len() >= 2 => {
                return TypedExpr::scalar(make_con(
                    TAG_JUST,
                    "Just",
                    vec![prim(
                        PrimOp::ArrayGet,
                        vec![args[0].expr.clone(), args[1].expr.clone()],
                    )],
                ));
            }
            "newBuffer" if !args.is_empty() => {
                return TypedExpr::scalar(make_con(
                    TAG_JUST,
                    "Just",
                    vec![prim(PrimOp::BytesNew, vec![args[0].expr.clone()])],
                ));
            }
            "setBits8" if args.len() >= 3 => {
                return TypedExpr::scalar(prim(
                    PrimOp::BytesSet,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "getBits8" if args.len() >= 2 => {
                return TypedExpr::scalar(prim(
                    PrimOp::BytesGet,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "newIORef" if !args.is_empty() => {
                return TypedExpr::scalar(prim(PrimOp::RefNew, vec![args[0].expr.clone()]));
            }
            "readIORef" if !args.is_empty() => {
                return TypedExpr::scalar(prim(PrimOp::RefGet, vec![args[0].expr.clone()]));
            }
            "modifyIORef" if args.len() >= 2 => {
                let rv = args[0].expr.clone();
                let new_v = call_closure(
                    args[1].expr.clone(),
                    vec![prim(PrimOp::RefGet, vec![rv.clone()])],
                );
                return TypedExpr::scalar(prim(PrimOp::RefSet, vec![rv, new_v]));
            }
            "terminal" if args.len() >= 2 => {
                let tfn = self.ensure_rt_terminal();
                return TypedExpr::scalar(app(tfn, vec![args[1].expr.clone()]));
            }
            "many" if !args.is_empty() => {
                let mfn = self.ensure_rt_many();
                return TypedExpr::scalar(app(mfn, vec![args[0].expr.clone()]));
            }
            "parse" if args.len() >= 2 => {
                return TypedExpr::scalar(call_closure(
                    args[0].expr.clone(),
                    vec![args[1].expr.clone()],
                ));
            }
            _ => {}
        }

        if let Some(Binding::LocalFn {
            sym,
            caps,
            arity,
            ret_float,
        }) = env.get(raw).cloned()
        {
            let mut full: Vec<FrontendExpr> = caps.iter().map(var).collect();
            let a_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
            if a_exprs.len() < arity {
                let rem = arity - a_exprs.len();
                return TypedExpr::scalar(self.partial_app(&sym, a_exprs, caps, rem));
            }
            full.extend(a_exprs);
            return TypedExpr {
                expr: app(sym, full),
                is_float: ret_float,
                is_str: false,
            };
        }
        if let Some(Binding::Val { var: v, .. }) = env.get(raw) {
            return TypedExpr::scalar(call_closure(
                var(v),
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }
        if let Some((cname, tag, arity)) = self.known_ctors.get(raw).cloned() {
            let _ = arity;
            return TypedExpr::scalar(make_con(
                tag,
                cname,
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }
        if let Some((sym, arity, _)) = self.mod_fns.get(raw).cloned() {
            let ret_f = self.fn_sigs.get(raw).is_some_and(|s| s.ret_is_float);
            let a_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
            if a_exprs.len() < arity {
                let rem = arity - a_exprs.len();
                return TypedExpr::scalar(self.partial_app(&sym, a_exprs, Vec::new(), rem));
            }
            return TypedExpr {
                expr: app(sym, a_exprs),
                is_float: ret_f,
                is_str: false,
            };
        }
        if raw.starts_with(|c: char| c.is_ascii_uppercase()) {
            let tag = self.ctors.get_or_register(raw, args.len());
            self.known_ctors
                .insert(raw.to_owned(), (raw.to_owned(), tag, args.len()));
            return TypedExpr::scalar(make_con(
                tag,
                raw,
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }
        TypedExpr::scalar(app(
            clean_sym(raw),
            args.into_iter().map(|a| a.expr).collect(),
        ))
    }

    fn lower_if(
        &mut self,
        ife: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cond = self
            .lower_expr(ife.child_rule("Expr").unwrap(), env, scope)?
            .expr;
        let tes = ife.child_rules("TypeExpr");
        let t = self.lower_type_expr(tes[0], env, scope)?;
        let e = self.lower_type_expr(tes[1], env, scope)?;
        Ok(TypedExpr {
            expr: if_else(cond, t.expr, e.expr),
            is_float: t.is_float || e.is_float,
            is_str: t.is_str || e.is_str,
        })
    }

    fn lower_case(
        &mut self,
        c: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let scrut = self
            .lower_expr(c.child_rule("Expr").unwrap(), env, scope)?
            .expr;
        let sv = self.fresh.fresh("_c");
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let alts = c.child_rule("Block").unwrap().find_all("CaseAlt");
        let body = self.lower_case_alts(&sv, &alts, env, &s2)?;
        Ok(TypedExpr::scalar(let_in(sv, scrut, body)))
    }

    fn lower_case_alts(
        &mut self,
        sv: &str,
        alts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let arm_funcs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut arms: Vec<PatArm<'static>> = Vec::with_capacity(alts.len());
        for alt in alts {
            let pat = self.lower_pat_node(alt.child_rule("OpExpr").unwrap())?;
            let rhs_te = alt
                .child_rule("CaseRHS")
                .and_then(|r| r.child_rule("TypeExpr"))
                .cloned();
            let oe = env.clone();
            let ct_s = self.ctors.clone();
            let kc_s = self.known_ctors.clone();
            let fs_s = self.fn_sigs.clone();
            let mf_s = self.mod_fns.clone();
            let mn_s = self.mod_name.clone();
            let ig_s = self.in_grammar;
            let af = arm_funcs.clone();

            arms.push((
                pat,
                None,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = LowerCtx {
                        ctors: ct_s,
                        funcs: Vec::new(),
                        fresh: fr.clone(),
                        known_ctors: kc_s,
                        fn_sigs: fs_s,
                        mod_fns: mf_s,
                        eta_cache: BTreeMap::new(),
                        rt_emitted: BTreeSet::new(),
                        mod_name: mn_s,
                        in_grammar: ig_s,
                        entry_target: None,
                    };
                    let mut env2 = oe;
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                            },
                        );
                    }
                    let e = rhs_te
                        .as_ref()
                        .map(|te| {
                            sub.lower_type_expr(te, &env2, p_scope)
                                .map(|t| t.expr)
                                .unwrap_or_else(|_| unit())
                        })
                        .unwrap_or_else(unit);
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

    fn lower_do_block(
        &mut self,
        db: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let blk = db.child_rule("Block").unwrap();
        let acts = blk.find_all("DoAct");
        if self.in_grammar {
            let st_v = self.fresh.fresh("_gst");
            let mut s2 = scope.clone();
            s2.insert(st_v.clone());
            let body = self.lower_grammar_do(&acts, &st_v, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(
                vec![st_v],
                body,
                scope,
            )));
        }
        self.lower_io_do(&acts, env, scope)
    }

    fn lower_io_do(
        &mut self,
        acts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if acts.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        let act = acts[0];
        let rest = &acts[1..];
        if let Some(nb) = act.child_rule("NonEmptyBlock") {
            let lbs = nb.find_all("LetBlock");
            return self.lower_io_let_in_do(&lbs, rest, env, scope);
        }
        if act.has_token("<-") {
            let rhs_e = act.child_rule("Expr").unwrap();
            let rhs = self.lower_expr(rhs_e, env, scope)?;
            let bname = if let Some(dbn) = act.child_rule("DoBindName") {
                dbn.collect_text().trim().to_owned()
            } else {
                "_".to_owned()
            };
            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&bname)));
            let mut env2 = env.clone();
            if bname != "_" {
                env2.insert(
                    bname,
                    Binding::Val {
                        var: vn.clone(),
                        is_float: rhs.is_float,
                    },
                );
            }
            let mut s2 = scope.clone();
            s2.insert(vn.clone());
            let tail = self.lower_io_do(rest, &env2, &s2)?;
            return Ok(TypedExpr {
                expr: let_in(vn, rhs.expr, tail.expr),
                is_float: tail.is_float,
                is_str: tail.is_str,
            });
        }
        if let Some(e) = act.child_rule("Expr") {
            let head = self.lower_expr(e, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_io_do(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
                is_str: tail.is_str,
            });
        }
        self.lower_io_do(rest, env, scope)
    }

    fn lower_io_let_in_do(
        &mut self,
        lbs: &[&CstNode],
        rest_acts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut local_sigs = BTreeMap::new();
        for lb in lbs {
            if let Some(td) = lb.child_rule("TopDecl")
                && let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let sig = parse_fn_sig(tyd.child_rule("TypeExpr"));
                for nm in tyd.child_rules("Name") {
                    local_sigs.insert(clean_idr_name(nm), sig.clone());
                }
            }
        }
        self.lower_io_let_in_do_with_sigs(lbs, &local_sigs, rest_acts, env, scope)
    }

    fn lower_io_let_in_do_with_sigs(
        &mut self,
        lbs: &[&CstNode],
        local_sigs: &BTreeMap<String, FnSig>,
        rest_acts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if lbs.is_empty() {
            return self.lower_io_do(rest_acts, env, scope);
        }
        let lb = lbs[0];
        let rest_lbs = &lbs[1..];
        if let Some(binder) = lb.child_rule("LetBinder") {
            let lhs = binder.child_rule("Expr").unwrap();
            let rhs_te = binder.child_rules("TypeExpr").into_iter().last().unwrap();
            if let Some((head, arg_names)) = extract_let_fn_head(lhs) {
                let env2 = self.lower_let_fn_binder(
                    &head,
                    &arg_names,
                    rhs_te,
                    local_sigs.get(&head),
                    env,
                    scope,
                )?;
                return self
                    .lower_io_let_in_do_with_sigs(rest_lbs, local_sigs, rest_acts, &env2, scope);
            }
            let rhs = self.lower_type_expr(rhs_te, env, scope)?;
            let raw = lhs.collect_text().trim().to_owned();
            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
            let mut env2 = env.clone();
            env2.insert(
                raw,
                Binding::Val {
                    var: vn.clone(),
                    is_float: rhs.is_float,
                },
            );
            let mut s2 = scope.clone();
            s2.insert(vn.clone());
            let tail =
                self.lower_io_let_in_do_with_sigs(rest_lbs, local_sigs, rest_acts, &env2, &s2)?;
            return Ok(TypedExpr {
                expr: let_in(vn, rhs.expr, tail.expr),
                is_float: tail.is_float,
                is_str: tail.is_str,
            });
        }
        if lb.child_rule("TopDecl").is_some() {
            let env2 = self.lower_local_decls_block(lb, env, scope)?;
            return self
                .lower_io_let_in_do_with_sigs(rest_lbs, local_sigs, rest_acts, &env2, scope);
        }
        self.lower_io_let_in_do_with_sigs(rest_lbs, local_sigs, rest_acts, env, scope)
    }

    fn lower_grammar_do(
        &mut self,
        acts: &[&CstNode],
        st_var: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if acts.is_empty() {
            return Ok(make_con(TAG_LEFT, "Left", vec![int(0)]));
        }
        let act = acts[0];
        let rest = &acts[1..];
        if act.has_token("<-") {
            let rhs_e = act.child_rule("Expr").unwrap();
            let p_expr = self.lower_expr(rhs_e, env, scope)?.expr;
            let bname = act
                .child_rule("DoBindName")
                .map(|d| d.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned());
            let res_v = self.fresh.fresh("_pr");
            let pair_v = self.fresh.fresh("_pv");
            let val_v = self.fresh.fresh(&format!("_{}", clean_sym(&bname)));
            let st2_v = self.fresh.fresh("_gst2");
            let mut env2 = env.clone();
            if bname != "_" {
                env2.insert(
                    bname,
                    Binding::Val {
                        var: val_v.clone(),
                        is_float: false,
                    },
                );
            }
            let mut s2 = scope.clone();
            s2.insert(val_v.clone());
            s2.insert(st2_v.clone());
            let next_expr = if rest.is_empty() {
                make_con(
                    TAG_RIGHT,
                    "Right",
                    vec![make_con(
                        TAG_TUPLE2,
                        "_Tuple2",
                        vec![var(&val_v), var(&st2_v)],
                    )],
                )
            } else {
                self.lower_grammar_do(rest, &st2_v, &env2, &s2)?
            };
            return Ok(let_in(
                &res_v,
                call_closure(p_expr, vec![var(st_var)]),
                case_expr(
                    var(&res_v),
                    vec![
                        mimoid::frontend_ir::FrontendAlt {
                            tag: TAG_LEFT,
                            ctor_name: "Left".to_owned(),
                            bindings: vec![self.fresh.fresh("_err")],
                            body: var(&res_v),
                        },
                        mimoid::frontend_ir::FrontendAlt {
                            tag: TAG_RIGHT,
                            ctor_name: "Right".to_owned(),
                            bindings: vec![pair_v.clone()],
                            body: case_expr(
                                var(&pair_v),
                                vec![mimoid::frontend_ir::FrontendAlt {
                                    tag: TAG_TUPLE2,
                                    ctor_name: "_Tuple2".to_owned(),
                                    bindings: vec![val_v, st2_v],
                                    body: next_expr,
                                }],
                                None,
                            ),
                        },
                    ],
                    None,
                ),
            ));
        }
        if let Some(e) = act.child_rule("Expr") {
            let p_expr = self.lower_expr(e, env, scope)?.expr;
            if rest.is_empty() {
                return Ok(call_closure(p_expr, vec![var(st_var)]));
            }
        }
        self.lower_grammar_do(rest, st_var, env, scope)
    }

    fn lower_lam(
        &mut self,
        lam: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(nb) = lam.child_rule("NonEmptyBlock") {
            let av = self.fresh.fresh("_carg");
            let mut s2 = scope.clone();
            s2.insert(av.clone());
            let alts = nb.find_all("CaseAlt");
            let body = self.lower_case_alts(&av, &alts, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![av], body, scope)));
        }
        if let Some(bl) = lam.child_rule("BindList")
            && let Some(te) = lam.child_rule("TypeExpr")
        {
            let mut env2 = env.clone();
            let mut s2 = scope.clone();
            let mut pvars = Vec::new();
            for bi in bl.child_rules("BindItem") {
                let raw = bi
                    .child_rule("SimpleExpr")
                    .map(|se| se.collect_text().trim().to_owned())
                    .unwrap_or_else(|| "_".to_owned());
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                env2.insert(
                    raw,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                    },
                );
                s2.insert(pv.clone());
                pvars.push(pv);
            }
            let body = self.lower_type_expr(te, &env2, &s2)?.expr;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_simple_expr(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(sre) = se.child_rule("SimplerExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        if let Some(sl) = sre.child_rule("StrLit") {
            let txt = sl.collect_text();
            let inner = txt
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or("");
            return Ok(TypedExpr::text(str_lit(unescape_string(inner))));
        }
        if let Some(lam) = sre.child_rule("Lam") {
            return self.lower_lam(lam, env, scope);
        }
        if let Some(be) = sre.child_rule("BracketedExpr") {
            return self.lower_bracketed_expr(be, env, scope);
        }
        if let Some(le) = sre.child_rule("ListExpr") {
            let mut cur = make_con(TAG_NIL, "Nil", Vec::new());
            for e in le.child_rules("Expr").into_iter().rev() {
                let v = self.lower_expr(e, env, scope)?.expr;
                cur = make_con(TAG_CONS, "Cons", vec![v, cur]);
            }
            return Ok(TypedExpr::scalar(cur));
        }
        if let Some(a) = sre.child_rule("Atom") {
            if let Some(c) = a.child_rule("Constant") {
                return lower_idr_constant(c);
            }
            if let Some(nm) = a.child_rule("Name") {
                let raw = clean_idr_name(nm);
                if raw == "empty" {
                    return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
                }
                if let Some(b) = env.get(&raw).cloned() {
                    return Ok(self.eval_binding(&b));
                }
                if let Some((cname, tag, arity)) = self.known_ctors.get(&raw).cloned() {
                    if arity == 0 {
                        return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
                    }
                    let ps: Vec<String> = (0..arity)
                        .map(|i| self.fresh.fresh(&format!("_ca{i}")))
                        .collect();
                    let body = make_con(tag, cname, ps.iter().map(var).collect());
                    return Ok(TypedExpr::scalar(self.lift_closure(
                        ps,
                        body,
                        &BTreeSet::new(),
                    )));
                }
                if matches!(raw.as_str(), "+" | "-" | "*" | "/" | "mod") {
                    let a0 = self.fresh.fresh("_op0");
                    let a1 = self.fresh.fresh("_op1");
                    let body = self
                        .combine_idr_op(
                            TypedExpr::scalar(var(&a0)),
                            &raw,
                            TypedExpr::scalar(var(&a1)),
                        )
                        .expr;
                    return Ok(TypedExpr::scalar(self.lift_closure(
                        vec![a0, a1],
                        body,
                        &BTreeSet::new(),
                    )));
                }
                if let Some((sym, arity, _)) = self.mod_fns.get(&raw).cloned() {
                    if arity == 0 {
                        let rf = self.fn_sigs.get(&raw).is_some_and(|s| s.ret_is_float);
                        return Ok(TypedExpr {
                            expr: app(sym, Vec::new()),
                            is_float: rf,
                            is_str: false,
                        });
                    }
                    return Ok(TypedExpr::scalar(self.eta_closure(&sym, Vec::new(), arity)));
                }
                if raw.starts_with(|ch: char| ch.is_ascii_uppercase()) {
                    let tag = self.ctors.get_or_register(&raw, 0);
                    self.known_ctors.insert(raw.clone(), (raw.clone(), tag, 0));
                    return Ok(TypedExpr::scalar(make_con(tag, raw, Vec::new())));
                }
                return Ok(TypedExpr::scalar(var(clean_sym(&raw))));
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_bracketed_expr(
        &mut self,
        be: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // Section `(+ rhs)`
        if let Some(iop) = be.child_rule("IOperator")
            && let Some(e) = be.child_rule("Expr")
        {
            let op = iop.collect_text().trim().to_owned();
            let rhs = self.lower_expr(e, env, scope)?;
            let av = self.fresh.fresh("_sec");
            let body = self
                .combine_idr_op(TypedExpr::scalar(var(&av)), &op, rhs)
                .expr;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![av], body, scope)));
        }
        // Check `(<expr> <op>)` right section or `()`
        let tes = be.child_rules("TypeExpr");
        if tes.is_empty()
            && be.child_rule("Tuple").is_none()
            && be.child_rule("NonEmptyTuple").is_none()
        {
            return Ok(TypedExpr::scalar(unit()));
        }
        let mut items = Vec::new();
        for te in &tes {
            items.push(self.lower_type_expr(te, env, scope)?);
        }
        if let Some(t) = be.child_rule("Tuple")
            && let Some(net) = t.child_rule("NonEmptyTuple")
        {
            for te in net.child_rules("TypeExpr") {
                items.push(self.lower_type_expr(te, env, scope)?);
            }
        } else if let Some(net) = be.child_rule("NonEmptyTuple") {
            for te in net.child_rules("TypeExpr") {
                items.push(self.lower_type_expr(te, env, scope)?);
            }
        }
        if items.len() == 1 {
            return Ok(items.into_iter().next().unwrap());
        }
        if items.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        Ok(TypedExpr::scalar(self.build_tuple_expr(
            items.into_iter().map(|t| t.expr).collect(),
        )))
    }

    fn extract_clause_arg_pats(&mut self, ca: &CstNode) -> Result<Vec<Pat>, String> {
        let Some(oe) = ca.child_rule("OpExpr") else {
            return Ok(Vec::new());
        };
        let Some(oeb) = oe.child_rule("OpExprBase") else {
            return Ok(Vec::new());
        };
        let Some(ae) = oeb.child_rule("AppExpr") else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for arg in ae.child_rules("ArgExpr") {
            if let Some(se) = arg.child_rule("SimpleExpr") {
                out.push(self.lower_simple_pat(se)?);
            }
        }
        Ok(out)
    }

    fn lower_pat_node(&mut self, oe: &CstNode) -> Result<Pat, String> {
        let Some(oeb) = oe.child_rule("OpExprBase") else {
            return Ok(Pat::Wild);
        };
        let ae = oeb.child_rule("AppExpr").unwrap();
        let tail = oeb.child_rule("OpTail");
        let head_pat = self.lower_pat_app(ae)?;
        if let Some(tl) = tail
            && let Some(iop) = tl.child_rule("IOperator")
            && iop.collect_text().trim() == "::"
            && let Some(rhs_e) = tl.child_rule("Expr")
            && let Some(rhs_oe) = rhs_e.child_rule("OpExpr")
        {
            let rhs_p = self.lower_pat_node(rhs_oe)?;
            return Ok(Pat::Con {
                ctor: "Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![head_pat, rhs_p],
            });
        }
        Ok(head_pat)
    }

    fn lower_pat_app(&mut self, ae: &CstNode) -> Result<Pat, String> {
        let Some(se) = ae.child_rule("SimpleExpr") else {
            return Ok(Pat::Wild);
        };
        let arg_nodes = ae.child_rules("ArgExpr");
        if arg_nodes.is_empty() {
            return self.lower_simple_pat(se);
        }
        let cname = se.collect_text().trim().to_owned();
        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in arg_nodes {
            if let Some(ase) = an.child_rule("SimpleExpr") {
                args.push(self.lower_simple_pat(ase)?);
            }
        }
        if cname == "Just" {
            return Ok(Pat::Con {
                ctor: "Just".to_owned(),
                tag: TAG_JUST,
                args,
            });
        }
        if cname == "Right" {
            return Ok(Pat::Con {
                ctor: "Right".to_owned(),
                tag: TAG_RIGHT,
                args,
            });
        }
        let tag = if let Some((_, t, _)) = self.known_ctors.get(&cname) {
            *t
        } else {
            let t = self.ctors.get_or_register(&cname, args.len());
            self.known_ctors
                .insert(cname.clone(), (cname.clone(), t, args.len()));
            t
        };
        Ok(Pat::Con {
            ctor: cname,
            tag,
            args,
        })
    }

    fn lower_simple_pat(&mut self, se: &CstNode) -> Result<Pat, String> {
        let Some(sre) = se.child_rule("SimplerExpr") else {
            return Ok(Pat::Wild);
        };
        if let Some(be) = sre.child_rule("BracketedExpr") {
            let mut items = Vec::new();
            for te in be.child_rules("TypeExpr") {
                if let Some(oe) = te.find_first("OpExpr") {
                    items.push(self.lower_pat_node(oe)?);
                }
            }
            if let Some(net) = be
                .child_rule("Tuple")
                .and_then(|t| t.child_rule("NonEmptyTuple"))
                .or_else(|| be.child_rule("NonEmptyTuple"))
            {
                for te in net.child_rules("TypeExpr") {
                    if let Some(oe) = te.find_first("OpExpr") {
                        items.push(self.lower_pat_node(oe)?);
                    }
                }
            }
            if items.len() == 1 {
                return Ok(items.into_iter().next().unwrap());
            }
            if !items.is_empty() {
                return Ok(self.build_tuple_pat(items));
            }
            return Ok(Pat::Wild);
        }
        if let Some(le) = sre.child_rule("ListExpr") {
            let mut cur = Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            };
            for e in le.child_rules("Expr").into_iter().rev() {
                let p = e
                    .child_rule("OpExpr")
                    .map(|oe| self.lower_pat_node(oe))
                    .transpose()?
                    .unwrap_or(Pat::Wild);
                cur = Pat::Con {
                    ctor: "Cons".to_owned(),
                    tag: TAG_CONS,
                    args: vec![p, cur],
                };
            }
            return Ok(cur);
        }
        if let Some(a) = sre.child_rule("Atom") {
            if let Some(c) = a.child_rule("Constant") {
                let te = lower_idr_constant(c)?;
                return Ok(match &te.expr {
                    FrontendExpr::IntLit(n) => Pat::Int(*n),
                    FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                    FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                    _ => Pat::Wild,
                });
            }
            if let Some(nm) = a.child_rule("Name") {
                let raw = clean_idr_name(nm);
                if raw == "Nothing" {
                    return Ok(Pat::Con {
                        ctor: "Nothing".to_owned(),
                        tag: TAG_NOTHING,
                        args: Vec::new(),
                    });
                }
                if let Some((cname, tag, _)) = self.known_ctors.get(&raw).cloned() {
                    return Ok(Pat::Con {
                        ctor: cname,
                        tag,
                        args: Vec::new(),
                    });
                }
                if raw.starts_with(|c: char| c.is_ascii_uppercase()) {
                    let tag = self.ctors.get_or_register(&raw, 0);
                    return Ok(Pat::Con {
                        ctor: raw,
                        tag,
                        args: Vec::new(),
                    });
                }
                return Ok(Pat::Var(raw));
            }
        }
        Ok(Pat::Wild)
    }

    fn eval_binding(&mut self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val { var: v, is_float } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
                is_str: false,
            },
            Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float,
            } => {
                if *arity == 0 && caps.is_empty() {
                    TypedExpr {
                        expr: app(sym, Vec::new()),
                        is_float: *ret_float,
                        is_str: false,
                    }
                } else {
                    TypedExpr::scalar(self.eta_closure(sym, caps.clone(), *arity))
                }
            }
        }
    }

    fn eta_closure(&mut self, sym: &str, caps: Vec<String>, arity: usize) -> FrontendExpr {
        if caps.is_empty()
            && let Some(cached) = self.eta_cache.get(sym)
        {
            return mimoid_lang_common::ir::closure(cached, Vec::new());
        }
        let eta = self.fresh.fresh(&format!("_eta_{sym}"));
        let mut full_params = caps.clone();
        let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
        for _ in 0..arity {
            let ap = self.fresh.fresh("_ea");
            call_args.push(var(&ap));
            full_params.push(ap);
        }
        self.funcs
            .push(simple_fn(&eta, false, full_params, app(sym, call_args)));
        if caps.is_empty() {
            self.eta_cache.insert(sym.to_owned(), eta.clone());
        }
        mimoid_lang_common::ir::closure(eta, caps.into_iter().map(var).collect())
    }

    fn partial_app(
        &mut self,
        sym: &str,
        supplied: Vec<FrontendExpr>,
        caps: Vec<String>,
        rem_arity: usize,
    ) -> FrontendExpr {
        let pap = self.fresh.fresh(&format!("_pap_{sym}"));
        let mut sup_vars = Vec::with_capacity(supplied.len());
        for _ in &supplied {
            sup_vars.push(self.fresh.fresh("_ps"));
        }
        let mut full_params = caps.clone();
        full_params.extend(sup_vars.clone());
        let mut rem_params = Vec::with_capacity(rem_arity);
        for _ in 0..rem_arity {
            rem_params.push(self.fresh.fresh("_pa"));
        }
        full_params.extend(rem_params.clone());
        let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
        call_args.extend(sup_vars.iter().map(var));
        call_args.extend(rem_params.into_iter().map(var));
        self.funcs
            .push(simple_fn(&pap, false, full_params, app(sym, call_args)));
        let mut clo_caps: Vec<FrontendExpr> = caps.into_iter().map(var).collect();
        clo_caps.extend(sup_vars.iter().map(var));
        let mut res = mimoid_lang_common::ir::closure(pap, clo_caps);
        for (sv, se) in sup_vars.into_iter().zip(supplied).rev() {
            res = let_in(sv, se, res);
        }
        res
    }

    fn build_tuple_expr(&mut self, fields: Vec<FrontendExpr>) -> FrontendExpr {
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
        make_con(tag, cname, fields)
    }

    fn build_tuple_pat(&mut self, pats: Vec<Pat>) -> Pat {
        let (tag, cname) = match pats.len() {
            2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
            3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
            4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
            k => {
                let nm = format!("_Tuple{k}");
                let t = self.ctors.get_or_register(&nm, k);
                (t, nm)
            }
        };
        Pat::Con {
            ctor: cname,
            tag,
            args: pats,
        }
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

    fn ensure_rt_unpack(&mut self) -> String {
        let fnm = clean_sym(&format!("_rt_{}__unpack", self.mod_name));
        if self.rt_emitted.insert(fnm.clone()) {
            let body = if_else(
                prim(
                    PrimOp::Ge,
                    vec![var("_i"), prim(PrimOp::StrLen, vec![var("_s")])],
                ),
                make_con(TAG_NIL, "Nil", Vec::new()),
                make_con(
                    TAG_CONS,
                    "Cons",
                    vec![
                        prim(PrimOp::StrByteAt, vec![var("_s"), var("_i")]),
                        app(
                            &fnm,
                            vec![var("_s"), prim(PrimOp::Add, vec![var("_i"), int(1)])],
                        ),
                    ],
                ),
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_s".to_owned(), "_i".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_map(&mut self) -> String {
        let fnm = clean_sym(&format!("_rt_{}__map", self.mod_name));
        if self.rt_emitted.insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(TAG_NIL, "Nil", Vec::new()),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_CONS,
                            "Cons",
                            vec![
                                call_closure(var("_f"), vec![var("_h")]),
                                app(&fnm, vec![var("_f"), var("_t")]),
                            ],
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_f".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_sm_insert(&mut self) -> String {
        let fnm = clean_sym(&format!("_rt_{}__sm_insert", self.mod_name));
        if self.rt_emitted.insert(fnm.clone()) {
            let body = case_expr(
                var("_m"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(
                            TAG_SM_NODE,
                            "_SMNode",
                            vec![
                                make_con(TAG_NIL, "Nil", Vec::new()),
                                var("_k"),
                                var("_v"),
                                make_con(TAG_NIL, "Nil", Vec::new()),
                            ],
                        ),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_SM_NODE,
                        ctor_name: "_SMNode".to_owned(),
                        bindings: vec![
                            "_l".to_owned(),
                            "_tk".to_owned(),
                            "_tv".to_owned(),
                            "_r".to_owned(),
                        ],
                        body: if_else(
                            prim(PrimOp::Lt, vec![var("_k"), var("_tk")]),
                            make_con(
                                TAG_SM_NODE,
                                "_SMNode",
                                vec![
                                    app(&fnm, vec![var("_k"), var("_v"), var("_l")]),
                                    var("_tk"),
                                    var("_tv"),
                                    var("_r"),
                                ],
                            ),
                            if_else(
                                prim(PrimOp::Gt, vec![var("_k"), var("_tk")]),
                                make_con(
                                    TAG_SM_NODE,
                                    "_SMNode",
                                    vec![
                                        var("_l"),
                                        var("_tk"),
                                        var("_tv"),
                                        app(&fnm, vec![var("_k"), var("_v"), var("_r")]),
                                    ],
                                ),
                                make_con(
                                    TAG_SM_NODE,
                                    "_SMNode",
                                    vec![var("_l"), var("_k"), var("_v"), var("_r")],
                                ),
                            ),
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_k".to_owned(), "_v".to_owned(), "_m".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_foldl(&mut self) -> String {
        let fnm = clean_sym(&format!("_rt_{}__foldl", self.mod_name));
        if self.rt_emitted.insert(fnm.clone()) {
            let body = case_expr(
                var("_xs"),
                vec![
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: var("_acc"),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: app(
                            &fnm,
                            vec![
                                var("_f"),
                                call_closure(var("_f"), vec![var("_acc"), var("_h")]),
                                var("_t"),
                            ],
                        ),
                    },
                    mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_SM_NODE,
                        ctor_name: "_SMNode".to_owned(),
                        bindings: vec![
                            "_l".to_owned(),
                            "_tk".to_owned(),
                            "_tv".to_owned(),
                            "_r".to_owned(),
                        ],
                        body: let_in(
                            "_a1",
                            app(&fnm, vec![var("_f"), var("_acc"), var("_l")]),
                            let_in(
                                "_a2",
                                call_closure(var("_f"), vec![var("_a1"), var("_tv")]),
                                app(&fnm, vec![var("_f"), var("_a2"), var("_r")]),
                            ),
                        ),
                    },
                ],
                None,
            );
            self.funcs.push(simple_fn(
                &fnm,
                false,
                vec!["_f".to_owned(), "_acc".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        fnm
    }

    fn ensure_rt_terminal(&mut self) -> String {
        let body_fn = clean_sym(&format!("_rt_{}__term_fn", self.mod_name));
        let wrap_fn = clean_sym(&format!("_rt_{}__terminal", self.mod_name));
        if self.rt_emitted.insert(wrap_fn.clone()) {
            // body_fn(pred, toks) -> case toks of Nil -> Left 0; Cons(hd, tl) -> let tok = unwrap(hd) in case pred(tok) of Just v => Right (v, tl); Nothing => Left 0
            let tok_v = "_raw_tok".to_owned();
            let unwrap_e = case_expr(
                var("_hd"),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: self.ctors.get_or_register("MkBounded", 3),
                    ctor_name: "MkBounded".to_owned(),
                    bindings: vec!["_val".to_owned(), "_e".to_owned(), "_b".to_owned()],
                    body: var("_val"),
                }],
                Some(var("_hd")),
            );
            let body = case_expr(
                var("_toks"),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_hd".to_owned(), "_tl".to_owned()],
                    body: let_in(
                        &tok_v,
                        unwrap_e,
                        case_expr(
                            call_closure(var("_pred"), vec![var(&tok_v)]),
                            vec![mimoid::frontend_ir::FrontendAlt {
                                tag: TAG_JUST,
                                ctor_name: "Just".to_owned(),
                                bindings: vec!["_pv".to_owned()],
                                body: make_con(
                                    TAG_RIGHT,
                                    "Right",
                                    vec![make_con(
                                        TAG_TUPLE2,
                                        "_Tuple2",
                                        vec![var("_pv"), var("_tl")],
                                    )],
                                ),
                            }],
                            Some(make_con(TAG_LEFT, "Left", vec![int(0)])),
                        ),
                    ),
                }],
                Some(make_con(TAG_LEFT, "Left", vec![int(0)])),
            );
            self.funcs.push(simple_fn(
                &body_fn,
                false,
                vec!["_pred".to_owned(), "_toks".to_owned()],
                body,
            ));
            self.funcs.push(simple_fn(
                &wrap_fn,
                false,
                vec!["_pred".to_owned()],
                mimoid_lang_common::ir::closure(&body_fn, vec![var("_pred")]),
            ));
        }
        wrap_fn
    }

    fn ensure_rt_many(&mut self) -> String {
        let go_fn = clean_sym(&format!("_rt_{}__many_go", self.mod_name));
        let body_fn = clean_sym(&format!("_rt_{}__many_fn", self.mod_name));
        let wrap_fn = clean_sym(&format!("_rt_{}__many", self.mod_name));
        if self.rt_emitted.insert(wrap_fn.clone()) {
            let rev_fn = clean_sym(&format!("_rt_{}__rev", self.mod_name));
            let rev_body = case_expr(
                var("_xs"),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &rev_fn,
                        vec![
                            var("_t"),
                            make_con(TAG_CONS, "Cons", vec![var("_h"), var("_acc")]),
                        ],
                    ),
                }],
                Some(var("_acc")),
            );
            self.funcs.push(simple_fn(
                &rev_fn,
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                rev_body,
            ));

            let go_body = case_expr(
                call_closure(var("_p"), vec![var("_toks")]),
                vec![mimoid::frontend_ir::FrontendAlt {
                    tag: TAG_RIGHT,
                    ctor_name: "Right".to_owned(),
                    bindings: vec!["_pair".to_owned()],
                    body: case_expr(
                        var("_pair"),
                        vec![mimoid::frontend_ir::FrontendAlt {
                            tag: TAG_TUPLE2,
                            ctor_name: "_Tuple2".to_owned(),
                            bindings: vec!["_v".to_owned(), "_st2".to_owned()],
                            body: app(
                                &go_fn,
                                vec![
                                    var("_p"),
                                    var("_st2"),
                                    make_con(TAG_CONS, "Cons", vec![var("_v"), var("_acc")]),
                                ],
                            ),
                        }],
                        None,
                    ),
                }],
                Some(make_con(
                    TAG_RIGHT,
                    "Right",
                    vec![make_con(
                        TAG_TUPLE2,
                        "_Tuple2",
                        vec![
                            app(
                                &rev_fn,
                                vec![var("_acc"), make_con(TAG_NIL, "Nil", Vec::new())],
                            ),
                            var("_toks"),
                        ],
                    )],
                )),
            );
            self.funcs.push(simple_fn(
                &go_fn,
                false,
                vec!["_p".to_owned(), "_toks".to_owned(), "_acc".to_owned()],
                go_body,
            ));
            self.funcs.push(simple_fn(
                &body_fn,
                false,
                vec!["_p".to_owned(), "_toks".to_owned()],
                app(
                    &go_fn,
                    vec![
                        var("_p"),
                        var("_toks"),
                        make_con(TAG_NIL, "Nil", Vec::new()),
                    ],
                ),
            ));
            self.funcs.push(simple_fn(
                &wrap_fn,
                false,
                vec!["_p".to_owned()],
                mimoid_lang_common::ir::closure(&body_fn, vec![var("_p")]),
            ));
        }
        wrap_fn
    }

    fn ensure_rt_alt(&mut self) -> String {
        let body_fn = clean_sym(&format!("_rt_{}__alt_fn", self.mod_name));
        let wrap_fn = clean_sym(&format!("_rt_{}__alt", self.mod_name));
        if self.rt_emitted.insert(wrap_fn.clone()) {
            let body = let_in(
                "_res",
                call_closure(var("_p"), vec![var("_toks")]),
                case_expr(
                    var("_res"),
                    vec![mimoid::frontend_ir::FrontendAlt {
                        tag: TAG_RIGHT,
                        ctor_name: "Right".to_owned(),
                        bindings: vec!["_ok".to_owned()],
                        body: var("_res"),
                    }],
                    Some(call_closure(var("_q"), vec![var("_toks")])),
                ),
            );
            self.funcs.push(simple_fn(
                &body_fn,
                false,
                vec!["_p".to_owned(), "_q".to_owned(), "_toks".to_owned()],
                body,
            ));
            self.funcs.push(simple_fn(
                &wrap_fn,
                false,
                vec!["_p".to_owned(), "_q".to_owned()],
                mimoid_lang_common::ir::closure(&body_fn, vec![var("_p"), var("_q")]),
            ));
        }
        wrap_fn
    }
}

fn idr_promote_lit(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        match e {
            FrontendExpr::IntLit(n) => float_lit(n as f64),
            other => other,
        }
    } else {
        e
    }
}

/// Collect the declarations of a block in source order, flattening `mutual`.
/// Fails on the first declaration that is neither lowered nor no-code (ADR 0051).
fn collect_top_decls_flattened(node: &CstNode) -> Result<Vec<&CstNode>, String> {
    let mut out = Vec::new();
    collect_td_rec(node, &mut out)?;
    Ok(out)
}

fn collect_td_rec<'a>(node: &'a CstNode, out: &mut Vec<&'a CstNode>) -> Result<(), String> {
    if node.kind == "TopDecl" {
        if let Some(md) = node.child_rule("MutualDecls")
            && let Some(mb) = md.child_rule("MutualBody")
        {
            for ch in &mb.children {
                collect_td_rec(ch, out)?;
            }
            return Ok(());
        }
        check_top_decl(node)?;
        out.push(node);
        return Ok(());
    }
    for ch in &node.children {
        if !matches!(ch.kind.as_str(), "WhereBlock" | "Let" | "DoBlock") {
            collect_td_rec(ch, out)?;
        }
    }
    Ok(())
}

/// Classify one `TopDecl` (ADR 0051).
/// Lowered: definitions whose head can be read. No-code: `data` (registered), type
/// declarations, directives (`%default`, `%builtin`, `%cg`, ...), fixity declarations,
/// `failing` blocks, and interfaces without default implementations.
/// Everything else is an unsupported declaration.
fn check_top_decl(td: &CstNode) -> Result<(), String> {
    let Some(decl) = td.children.iter().find(|c| !c.is_token) else {
        return Ok(());
    };
    match decl.kind.as_str() {
        "Definition" if clause_head_and_arity(decl).is_some() => Ok(()),
        "DataDecl" | "LocalClaim" | "Directive" | "FixDecl" | "FailDecls" | "BuiltinDecl"
        | "CgDirectiveDecl" => Ok(()),
        "IfaceDecl" if decl.find_first("Definition").is_none() => Ok(()),
        _ => Err(unsupported_declaration(decl)),
    }
}

fn extract_let_fn_head(lhs_e: &CstNode) -> Option<(String, Vec<String>)> {
    let oe = lhs_e.child_rule("OpExpr")?;
    let oeb = oe.child_rule("OpExprBase")?;
    let ae = oeb.child_rule("AppExpr")?;
    let arg_nodes = ae.child_rules("ArgExpr");
    if arg_nodes.is_empty() {
        return None;
    }
    let se = ae.child_rule("SimpleExpr")?;
    let head = se
        .child_rule("SimplerExpr")
        .and_then(|s| s.child_rule("Atom"))
        .and_then(|a| a.child_rule("Name"))
        .map(clean_idr_name)?;
    let args = arg_nodes
        .into_iter()
        .map(|an| {
            an.child_rule("SimpleExpr")
                .map(|ase| ase.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned())
        })
        .collect();
    Some((head, args))
}

fn clause_head_and_arity(def: &CstNode) -> Option<(String, usize)> {
    let ca = def.child_rule("ClauseAt")?;
    let oe = ca.child_rule("OpExpr")?;
    let oeb = oe.child_rule("OpExprBase")?;
    let ae = oeb.child_rule("AppExpr")?;
    let se = ae.child_rule("SimpleExpr")?;
    let raw = se
        .child_rule("SimplerExpr")
        .and_then(|s| s.child_rule("Atom"))
        .and_then(|a| a.child_rule("Name"))
        .map(clean_idr_name)?;
    let arity = ae.child_rules("ArgExpr").len();
    Some((raw, arity))
}

fn split_top_level_arrows(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth = depth.saturating_sub(1),
            b'-' if depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'>' => {
                parts.push(s[start..i].trim());
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(s[start..].trim());
    parts
}

fn parse_fn_sig(te: Option<&CstNode>) -> FnSig {
    let Some(t) = te else {
        return FnSig::default();
    };
    let raw_txt = t.collect_text();
    let is_grammar = raw_txt.contains("Grammar");
    let parts = split_top_level_arrows(&raw_txt);
    let param_is_float = if parts.len() > 1 {
        parts[..parts.len() - 1]
            .iter()
            .map(|p| p.trim().contains("Double"))
            .collect()
    } else {
        Vec::new()
    };
    let ret_is_float = parts.last().is_some_and(|p| p.trim() == "Double");
    FnSig {
        param_is_float,
        ret_is_float,
        is_grammar,
    }
}

fn count_pi_args(te: Option<&CstNode>) -> usize {
    let Some(t) = te else {
        return 0;
    };
    t.collect_text().matches("->").count()
}

fn clean_idr_name(nm: &CstNode) -> String {
    let t = nm.collect_text();
    let tr = t.trim();
    if tr.starts_with('(') && tr.ends_with(')') {
        tr[1..tr.len() - 1].trim().to_owned()
    } else {
        tr.to_owned()
    }
}

fn lower_idr_constant(c: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_token_kind(c, "CharTok") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        return Ok(TypedExpr::scalar(int(unescape_string(inner)
            .chars()
            .next()
            .map(|ch| ch as i64)
            .unwrap_or(0))));
    }
    if let Some(tok) = find_token_kind(c, "NumberTok") {
        let s = tok.text.trim();
        if s.contains('.') {
            let v: f64 = s
                .parse()
                .map_err(|e| format!("bad Idris float '{s}': {e}"))?;
            return Ok(TypedExpr::float(float_lit(v)));
        }
        let clean: String = s.chars().filter(|ch| *ch != '_').collect();
        let v: i64 = clean
            .parse()
            .map_err(|e| format!("bad Idris int '{s}': {e}"))?;
        return Ok(TypedExpr::scalar(int(v)));
    }
    Ok(TypedExpr::scalar(int(0)))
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
