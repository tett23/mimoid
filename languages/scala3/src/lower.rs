//! CST -> `FrontendCoreModule` lowering for Scala 3 via `libpeghs` (`Scala3.hpeg`).

use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, float_lit, if_else,
    int, let_in, make_con, make_mimoid_entry, make_module, prim, rt_println, simple_fn, str_lit,
    throw_expr, try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{ModuleInterface, NameEnv};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unsupported_declaration};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

const SCALA3_GRAMMAR: &str = include_str!("../grammar/Scala3.hpeg");
const SCALA3_TRIVIA: &[&str] = &["Ws", "Comment", "Newline"];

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
    let loaded = PeghsGrammar::load(SCALA3_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Scala3 grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, SCALA3_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The Scala 3 frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse,
    collect_interface,
    compile_source,
    dump_cst,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, SCALA3_TRIVIA)?.cst)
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
    ctx.lower_compilation_unit(cst, is_entry)?;
    Ok(make_module("scala3", ctx.ctors, ctx.funcs))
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
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
            is_str: false,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: true,
        }
    }
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    /// `case class` field metadata: field_name -> list of `(ctor_name, tag, arity, index)`.
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    /// Known top-level/case-class ctors in this module: `name -> (full_ctor_name, tag, arity)`.
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    /// Function return types (`sym -> is_float`) known in this file.
    fn_ret_float: BTreeMap<String, bool>,
    current_object: Option<String>,
    /// Functions defined inside `current_object`.
    object_fns: BTreeSet<String>,
    entry_target: Option<String>,
}

impl LowerCtx {
    fn new() -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("_Cons", TAG_CONS, 2);
        ctors.register_fixed("None", TAG_NONE, 0);
        ctors.register_fixed("Some", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);

        let mut known_ctors = BTreeMap::new();
        known_ctors.insert("Nil".to_owned(), ("Nil".to_owned(), TAG_NIL, 0));
        known_ctors.insert("None".to_owned(), ("None".to_owned(), TAG_NONE, 0));
        known_ctors.insert("Some".to_owned(), ("Some".to_owned(), TAG_SOME, 1));

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::default(),
            field_accessors: BTreeMap::new(),
            known_ctors,
            fn_ret_float: BTreeMap::new(),
            current_object: None,
            object_fns: BTreeSet::new(),
            entry_target: None,
        }
    }

    fn lower_compilation_unit(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        let mut stats = Vec::new();
        for ch in &root.children {
            if ch.kind == "TopStats" {
                collect_list_nodes(ch, "TopStat", "TopMore", "TopStats", &mut stats);
            }
        }
        // Pass 1: register enums & case classes first so ctors are known before functions.
        for stat in &stats {
            if let Some(def) = stat.child_rule("Def")
                && let Some(tmpl) = def.child_rule("TmplDef")
            {
                if let Some(ed) = tmpl.child_rule("EnumDef") {
                    self.register_enum(ed);
                } else if let Some(cd) = tmpl.child_rule("ClassDef") {
                    self.register_case_class(cd);
                }
            }
        }
        // Pass 2: lower objects and top-level definitions (ADR 0051: every other
        // declaration is either no-code or reported as unsupported, in source order).
        for stat in &stats {
            self.lower_top_stat(stat, is_entry)?;
        }
        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.push(make_mimoid_entry(target));
        }
        Ok(())
    }

    /// Classify one `TopStat` (ADR 0051).
    /// Lowered: `def`, `object` (also `package object`).
    /// No-code: `import`/`export`, `end` markers, `type`, a `package` clause without a body,
    /// `enum`/`class`/`trait` without body definitions (registered in pass 1).
    /// Everything else is an unsupported declaration.
    fn lower_top_stat(&mut self, stat: &CstNode, is_entry: bool) -> Result<(), String> {
        if stat.child_rule("Import").is_some() || stat.child_rule("EndMarker").is_some() {
            return Ok(());
        }
        if let Some(pkg) = stat.child_rule("Packaging") {
            if let Some(obj) = pkg.child_rule("ObjectDef") {
                return self.lower_object(obj, is_entry);
            }
            if pkg.child_rule("PackageBody").is_none() {
                return Ok(());
            }
            return Err(unsupported_declaration(pkg));
        }
        let Some(def) = stat.child_rule("Def") else {
            return Err(unsupported_declaration(decl_node(stat)));
        };
        if let Some(dd) = def.child_rule("DefDef") {
            let f = self.lower_top_def(dd, None, &BTreeMap::new(), &BTreeSet::new())?;
            self.funcs.push(f);
            return Ok(());
        }
        if def.child_rule("TypeDef").is_some() {
            return Ok(());
        }
        if let Some(tmpl) = def.child_rule("TmplDef") {
            if let Some(obj) = tmpl.child_rule("ObjectDef") {
                return self.lower_object(obj, is_entry);
            }
            if let Some(cd) = tmpl
                .child_rule("ClassDef")
                .or_else(|| tmpl.child_rule("EnumDef"))
            {
                return ensure_registration_only(cd);
            }
            return Err(unsupported_declaration(decl_node(tmpl)));
        }
        Err(unsupported_declaration(decl_node(def)))
    }

    fn register_enum(&mut self, ed: &CstNode) {
        let Some(enum_name) = ed.child_rule("Id").map(node_id_text) else {
            return;
        };
        let mut tstats = Vec::new();
        if let Some(tmpl) = ed.child_rule("Template")
            && let Some(tb) = tmpl.child_rule("TemplateBody")
            && let Some(ts) = tb.child_rule("TemplateStats")
        {
            collect_list_nodes(
                ts,
                "TemplateStat",
                "TemplateMore",
                "TemplateStats",
                &mut tstats,
            );
        }
        for ts in tstats {
            if let Some(ec) = ts.child_rule("EnumCase") {
                if let Some(cc) = ec.child_rule("ClassConstr") {
                    // Single case CaseName(params...)
                    let Some(case_name) = ec.child_rule("Id").map(node_id_text) else {
                        continue;
                    };
                    let fields = extract_cls_param_names(cc);
                    let full = format!("{enum_name}__{case_name}");
                    let tag = self.ctors.get_or_register(&full, fields.len());
                    self.known_ctors
                        .insert(full.clone(), (full.clone(), tag, fields.len()));
                    self.known_ctors
                        .insert(case_name, (full.clone(), tag, fields.len()));
                } else {
                    // case R, B
                    for id_node in ec.child_rules("Id") {
                        let case_name = node_id_text(id_node);
                        let full = format!("{enum_name}__{case_name}");
                        let tag = self.ctors.get_or_register(&full, 0);
                        self.known_ctors
                            .insert(full.clone(), (full.clone(), tag, 0));
                        self.known_ctors.insert(case_name, (full, tag, 0));
                    }
                }
            }
        }
    }

    fn register_case_class(&mut self, cd: &CstNode) {
        let Some(cname) = cd.child_rule("Id").map(node_id_text) else {
            return;
        };
        let fields = cd
            .child_rule("ClassConstr")
            .map(extract_cls_param_names)
            .unwrap_or_default();
        let arity = fields.len();
        let tag = self.ctors.get_or_register(&cname, arity);
        self.known_ctors
            .insert(cname.clone(), (cname.clone(), tag, arity));
        for (idx, fname) in fields.into_iter().enumerate() {
            self.field_accessors
                .entry(fname)
                .or_default()
                .push((cname.clone(), tag, arity, idx));
        }
    }

    fn lower_object(&mut self, obj: &CstNode, is_entry: bool) -> Result<(), String> {
        let obj_name = obj
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("object missing Id")?;
        let mut tstats = Vec::new();
        if let Some(tmpl) = obj.child_rule("Template")
            && let Some(tb) = tmpl.child_rule("TemplateBody")
            && let Some(ts) = tb.child_rule("TemplateStats")
        {
            collect_list_nodes(
                ts,
                "TemplateStat",
                "TemplateMore",
                "TemplateStats",
                &mut tstats,
            );
        }

        let prev_obj = self.current_object.replace(obj_name.clone());
        let prev_fns = std::mem::take(&mut self.object_fns);

        // Register all defs inside the object first so mutual/forward calls work.
        for ts in &tstats {
            if let Some(def) = ts.child_rule("Def") {
                if let Some(tmpl) = def.child_rule("TmplDef") {
                    if let Some(ed) = tmpl.child_rule("EnumDef") {
                        self.register_enum(ed);
                    } else if let Some(cd) = tmpl.child_rule("ClassDef") {
                        self.register_case_class(cd);
                    }
                } else if let Some(dd) = def.child_rule("DefDef")
                    && let Some(id_n) = dd.child_rule("Id")
                {
                    let mname = node_id_text(id_n);
                    let full_sym = clean_sym(&format!("{obj_name}__{mname}"));
                    self.object_fns.insert(mname);
                    let ret_f = dd
                        .child_rule("Type")
                        .is_some_and(|t| is_float_type_text(&t.collect_text()));
                    self.fn_ret_float.insert(full_sym, ret_f);
                }
            }
        }

        // ADR 0051: lowered `def`; no-code `import`, `end`, `type`, and `enum`/`class`/`trait`
        // without body definitions; everything else is unsupported.
        for ts in &tstats {
            if ts.child_rule("Import").is_some() || ts.child_rule("EndMarker").is_some() {
                continue;
            }
            let Some(def) = ts.child_rule("Def") else {
                return Err(unsupported_declaration(decl_node(ts)));
            };
            if def.child_rule("TypeDef").is_some() {
                continue;
            }
            if let Some(tmpl) = def.child_rule("TmplDef") {
                if let Some(cd) = tmpl
                    .child_rule("ClassDef")
                    .or_else(|| tmpl.child_rule("EnumDef"))
                {
                    ensure_registration_only(cd)?;
                    continue;
                }
                return Err(unsupported_declaration(decl_node(tmpl)));
            }
            let Some(dd) = def.child_rule("DefDef") else {
                return Err(unsupported_declaration(decl_node(def)));
            };
            let f = self.lower_top_def(dd, Some(&obj_name), &BTreeMap::new(), &BTreeSet::new())?;
            let is_main = dd
                .child_rule("Id")
                .is_some_and(|n| node_id_text(n) == "main");
            if is_main && is_entry {
                if f.params.is_empty() {
                    self.entry_target = Some(f.name.clone());
                } else {
                    // main(args: Array[String]): generate 0-arg wrapper for mimoid_entry.
                    let wrap = format!("{}_entry0", f.name);
                    let target_call = f.name.clone();
                    self.entry_target = Some(wrap.clone());
                    self.funcs.push(f);
                    self.funcs.push(simple_fn(
                        wrap,
                        true,
                        Vec::new(),
                        app(target_call, vec![int(0)]),
                    ));
                    continue;
                }
            }
            self.funcs.push(f);
        }

        self.current_object = prev_obj;
        self.object_fns = prev_fns;
        Ok(())
    }

    fn lower_top_def(
        &mut self,
        dd: &CstNode,
        obj_name: Option<&str>,
        outer_env: &BTreeMap<String, Binding>,
        outer_scope: &BTreeSet<String>,
    ) -> Result<FrontendFunc, String> {
        let name = dd
            .child_rule("Id")
            .map(node_id_text)
            .ok_or("def missing Id")?;
        let sym = match obj_name {
            Some(o) => clean_sym(&format!("{o}__{name}")),
            None => clean_sym(&name),
        };
        let params_info = dd
            .child_rule("DefParamClauses")
            .map(extract_def_params)
            .unwrap_or_default();
        let ret_float = dd
            .child_rule("Type")
            .is_some_and(|t| is_float_type_text(&t.collect_text()));
        self.fn_ret_float.insert(sym.clone(), ret_float);

        let mut env = outer_env.clone();
        let mut scope = outer_scope.clone();
        let mut pnames = Vec::with_capacity(params_info.len());
        for (pname, is_flt, is_arr) in params_info {
            let v = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            env.insert(
                pname,
                Binding::Val {
                    var: v.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope.insert(v.clone());
            pnames.push(v);
        }
        let body = if let Some(b) = dd.child_rule("Body") {
            self.lower_body(b, &env, &scope)?.expr
        } else {
            unit()
        };
        Ok(simple_fn(sym, true, pnames, body))
    }

    fn lower_body(
        &mut self,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ib) = body.child_rule("IndentBlock")
            && let Some(blk) = ib.child_rule("Block")
        {
            return self.lower_block(blk, env, scope);
        }
        if let Some(cc) = body.child_rule("CaseClauses") {
            return self.lower_case_clauses_fn(cc, env, scope);
        }
        if let Some(e) = body.child_rule("Expr") {
            return self.lower_expr(e, env, scope);
        }
        if let Some(ec) = body.child_rule("ExprCaseClause") {
            let sv = self.fresh.fresh("_arg");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let arm = self.build_case_arm(ec, env)?;
            let empty_pat_env = BTreeMap::new();
            let match_e = compile_pat_arms(&sv, vec![arm], &empty_pat_env, &s2, &mut self.fresh);
            return Ok(TypedExpr::scalar(self.lift_closure(
                vec![sv],
                match_e,
                scope,
            )));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut stats = Vec::new();
        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut stats);
        self.lower_block_stats(&stats, env, scope)
    }

    fn lower_block_stats(
        &mut self,
        stats: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if stats.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        let stat = stats[0];
        let rest = &stats[1..];

        if let Some(def) = stat.child_rule("Def") {
            if let Some(pd) = def.child_rule("PatDef") {
                let is_var = stat_has_keyword(def, "var");
                let ids: Vec<String> = pd
                    .child_rule("Ids")
                    .map(|n| n.child_rules("Id").into_iter().map(node_id_text).collect())
                    .unwrap_or_default();
                let rhs = if let Some(b) = pd.child_rule("Body") {
                    self.lower_body(b, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                let mut is_flt = rhs.is_float;
                if let Some(t) = pd.child_rule("Type")
                    && is_float_type_text(&t.collect_text())
                {
                    is_flt = true;
                }
                if let Some(raw) = ids.first() {
                    let vn = self.fresh.fresh(&format!("_{}", clean_sym(raw)));
                    let mut env2 = env.clone();
                    let mut scope2 = scope.clone();
                    scope2.insert(vn.clone());
                    let bind_val = if is_var {
                        env2.insert(
                            raw.clone(),
                            Binding::MutCell {
                                cell: vn.clone(),
                                is_float: is_flt,
                                is_array: rhs.is_array,
                            },
                        );
                        prim(PrimOp::RefNew, vec![rhs.expr])
                    } else {
                        env2.insert(
                            raw.clone(),
                            Binding::Val {
                                var: vn.clone(),
                                is_float: is_flt,
                                is_array: rhs.is_array,
                            },
                        );
                        rhs.expr
                    };
                    let tail = self.lower_block_stats(rest, &env2, &scope2)?;
                    return Ok(TypedExpr {
                        expr: let_in(vn, bind_val, tail.expr),
                        is_float: tail.is_float,
                        is_array: tail.is_array,
                        is_str: tail.is_str,
                    });
                }
            } else if let Some(dd) = def.child_rule("DefDef") {
                let raw_name = dd
                    .child_rule("Id")
                    .map(node_id_text)
                    .ok_or("local def missing Id")?;
                let prefix = self.current_object.as_deref().unwrap_or("top");
                let lifted_sym = self
                    .fresh
                    .fresh(&format!("{prefix}__{}", clean_sym(&raw_name)));
                let params_info = dd
                    .child_rule("DefParamClauses")
                    .map(extract_def_params)
                    .unwrap_or_default();
                let ret_float = dd
                    .child_rule("Type")
                    .is_some_and(|t| is_float_type_text(&t.collect_text()));

                let mut inner_env = env.clone();
                let mut inner_scope = scope.clone();
                let mut raw_param_vars = Vec::with_capacity(params_info.len());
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
                    raw_param_vars.push(pv);
                }

                // Collect captures without knowing self-caps yet: lower first with temporary empty caps,
                // then rewrite self calls inside body once free vars are discovered!
                let self_bind_tmp = Binding::LocalFn {
                    sym: lifted_sym.clone(),
                    caps: Vec::new(),
                    ret_float,
                };
                inner_env.insert(raw_name.clone(), self_bind_tmp);

                let tmp_body = if let Some(b) = dd.child_rule("Body") {
                    self.lower_body(b, &inner_env, &inner_scope)?.expr
                } else {
                    unit()
                };

                let mut body_bound = BTreeSet::new();
                for pv in &raw_param_vars {
                    body_bound.insert(pv.clone());
                }
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &body_bound, &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                // Re-lower with actual `caps` if non-empty so recursive calls forward captures!
                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    inner_env.insert(
                        raw_name.clone(),
                        Binding::LocalFn {
                            sym: lifted_sym.clone(),
                            caps: caps.clone(),
                            ret_float,
                        },
                    );
                    if let Some(b) = dd.child_rule("Body") {
                        self.lower_body(b, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    }
                };

                let mut full_params = caps.clone();
                full_params.extend(raw_param_vars);
                self.fn_ret_float.insert(lifted_sym.clone(), ret_float);
                self.funcs.push(simple_fn(
                    lifted_sym.clone(),
                    false,
                    full_params,
                    final_body,
                ));

                let mut env2 = env.clone();
                env2.insert(
                    raw_name,
                    Binding::LocalFn {
                        sym: lifted_sym,
                        caps,
                        ret_float,
                    },
                );
                return self.lower_block_stats(rest, &env2, scope);
            }
            return self.lower_block_stats(rest, env, scope);
        }

        if let Some(expr_node) = stat.child_rule("Expr") {
            let head = self.lower_expr(expr_node, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_block_stats(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
                is_array: tail.is_array,
                is_str: tail.is_str,
            });
        }

        self.lower_block_stats(rest, env, scope)
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(fp) = node.child_rule("FunParams")
            && let Some(body) = node.child_rule("Body")
        {
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let pnames = extract_fun_param_names(fp);
            let mut pvars = Vec::with_capacity(pnames.len());
            for p in pnames {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&p)));
                env2.insert(
                    p,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
                scope2.insert(pv.clone());
                pvars.push(pv);
            }
            let body_e = self.lower_body(body, &env2, &scope2)?.expr;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }
        if let Some(e1) = node.child_rule("Expr1") {
            return self.lower_expr1(e1, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_expr1(
        &mut self,
        e1: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ife) = e1.child_rule("IfExpr")
            && let Some(ifr) = ife.child_rule("IfRest")
        {
            return self.lower_if_rest(ifr, env, scope);
        }
        if let Some(wr) = e1.child_rule("WhileRest") {
            return self.lower_while_rest(wr, env, scope);
        }
        if e1.has_token("try") {
            let bodies = e1.child_rules("Body");
            let try_body = if let Some(b0) = bodies.first() {
                self.lower_body(b0, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            let after_catch = if let Some(ct) = e1.child_rule("Catches")
                && let Some(cb) = ct.child_rule("CatchBody")
            {
                let ex_v = self.fresh.fresh("_ex");
                let mut s2 = scope.clone();
                s2.insert(ex_v.clone());
                let handler_e = self.lower_catch_body(cb, &ex_v, env, &s2)?;
                TypedExpr {
                    expr: try_catch(try_body.expr, ex_v, handler_e),
                    is_float: try_body.is_float,
                    is_array: try_body.is_array,
                    is_str: try_body.is_str,
                }
            } else {
                try_body
            };
            return Ok(after_catch);
        }
        if e1.has_token("throw") {
            let arg = if let Some(b) = e1.child_rule("Body") {
                self.lower_body(b, env, scope)?.expr
            } else {
                int(1)
            };
            return Ok(TypedExpr::scalar(throw_expr(arg)));
        }
        if e1.has_token("return") {
            if let Some(b) = e1.child_rule("Body") {
                return self.lower_body(b, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }
        if let Some(pf) = e1.child_rule("PostfixExpr") {
            // Assignment: PostfixExpr '=' Body
            if let Some(rhs_body) = e1.child_rule("Body") {
                let rhs = self.lower_body(rhs_body, env, scope)?;
                return self.lower_assign_target(pf, rhs, env, scope);
            }
            if let Some(inf) = pf.child_rule("InfixExpr") {
                return self.lower_infix_expr(inf, env, scope);
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_assign_target(
        &mut self,
        pf: &CstNode,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(inf) = pf.child_rule("InfixExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(pre) = inf.child_rule("PrefixExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(se) = pre.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(se0) = se.child_rule("SimpleExpr0") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let tails = se.child_rules("SimpleExprTail");
        if tails.is_empty()
            && let Some(sr) = se0.child_rule("SimpleRef")
            && let Some(id) = sr.child_rule("Id").map(node_id_text)
            && let Some(Binding::MutCell { cell, .. }) = env.get(&id)
        {
            return Ok(TypedExpr::scalar(prim(
                PrimOp::RefSet,
                vec![var(cell), rhs.expr],
            )));
        }
        // arr(i) = val
        if tails.len() == 1
            && let Some(args_n) = tails[0].child_rule("ArgumentExprs")
        {
            let target = self.lower_simple_expr0(se0, env, scope)?;
            let idx_args = self.extract_arg_exprs(args_n, env, scope)?;
            if idx_args.len() == 1 {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![target.expr, idx_args[0].expr.clone(), rhs.expr],
                )));
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_if_rest(
        &mut self,
        ifr: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cond = if let Some(e) = ifr.child_rule("Expr") {
            self.lower_expr(e, env, scope)?.expr
        } else if let Some(b0) = ifr.child_rule("Body") {
            self.lower_body(b0, env, scope)?.expr
        } else {
            bool_lit(false)
        };
        let bodies = ifr.child_rules("Body");
        let then_b = if ifr.child_rule("Expr").is_some() {
            bodies.first().copied()
        } else {
            bodies.get(1).copied()
        };
        let then_t = match then_b {
            Some(b) => self.lower_body(b, env, scope)?,
            None => TypedExpr::scalar(unit()),
        };
        let else_t = if let Some(ep) = ifr.child_rule("ElsePart")
            && let Some(eb) = ep.child_rule("Body")
        {
            self.lower_body(eb, env, scope)?
        } else {
            TypedExpr::scalar(unit())
        };
        Ok(TypedExpr {
            expr: if_else(cond, then_t.expr, else_t.expr),
            is_float: then_t.is_float || else_t.is_float,
            is_array: then_t.is_array || else_t.is_array,
            is_str: then_t.is_str || else_t.is_str,
        })
    }

    fn lower_while_rest(
        &mut self,
        wr: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cond = if let Some(e) = wr.child_rule("Expr") {
            self.lower_expr(e, env, scope)?.expr
        } else if let Some(b0) = wr.child_rule("Body") {
            self.lower_body(b0, env, scope)?.expr
        } else {
            bool_lit(false)
        };
        let bodies = wr.child_rules("Body");
        let body_n = if wr.child_rule("Expr").is_some() {
            bodies.first().copied()
        } else {
            bodies.get(1).copied()
        };
        let body_e = match body_n {
            Some(b) => self.lower_body(b, env, scope)?.expr,
            None => unit(),
        };
        Ok(TypedExpr::scalar(while_loop(cond, body_e)))
    }

    fn lower_catch_body(
        &mut self,
        cb: &CstNode,
        ex_v: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if let Some(be) = cb.child_rule("BlockExpr")
            && let Some(cc) = be.child_rule("CaseClauses")
        {
            return self.lower_match_cases(ex_v, cc, env, scope);
        }
        if let Some(ic) = cb.child_rule("IndentCases")
            && let Some(cc) = ic.child_rule("CaseClauses")
        {
            return self.lower_match_cases(ex_v, cc, env, scope);
        }
        if let Some(ec) = cb.child_rule("ExprCaseClause") {
            let arm = self.build_case_arm(ec, env)?;
            let empty_pat_env = BTreeMap::new();
            return Ok(compile_pat_arms(
                ex_v,
                vec![arm],
                &empty_pat_env,
                scope,
                &mut self.fresh,
            ));
        }
        if let Some(b) = cb.child_rule("Body") {
            return Ok(self.lower_body(b, env, scope)?.expr);
        }
        Ok(int(0))
    }

    fn lower_infix_expr(
        &mut self,
        inf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(first_pre) = inf.child_rule("PrefixExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let first = self.lower_prefix_expr(first_pre, env, scope)?;

        let mut rest: Vec<(String, TypedExpr)> = Vec::new();
        for tail in inf.child_rules("InfixTail") {
            let op = tail
                .child_rule("InfixOp")
                .map(|n| n.collect_text().trim().to_owned())
                .unwrap_or_default();
            let rhs = if let Some(pe) = tail.child_rule("PrefixExpr") {
                self.lower_prefix_expr(pe, env, scope)?
            } else if let Some(ca) = tail.child_rule("ColonArgument") {
                self.lower_colon_arg(ca, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            rest.push((op, rhs));
        }

        let mut base = if rest.is_empty() {
            first
        } else {
            // Compound assignments like `total += rhs`
            if rest.len() == 1 && matches!(rest[0].0.as_str(), "+=" | "-=" | "*=" | "/=") {
                return self.lower_compound_assign(
                    first_pre,
                    &rest[0].0,
                    rest[0].1.clone(),
                    env,
                    scope,
                );
            }
            let mut pos = 0;
            fold_infix(
                first,
                &rest,
                1,
                &mut pos,
                &scala_op_spec,
                &mut |l, op, r| combine_infix(l, op, r),
            )
        };

        // Match clauses after infix expr (`e match ...`)
        for mc in inf.child_rules("MatchClause") {
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let mut match_expr = int(0);
            if let Some(mcs) = mc.child_rule("MatchCases") {
                if let Some(cc) = mcs.child_rule("CaseClauses") {
                    match_expr = self.lower_match_cases(&sv, cc, env, &s2)?;
                } else if let Some(ic) = mcs.child_rule("IndentCases")
                    && let Some(cc) = ic.child_rule("CaseClauses")
                {
                    match_expr = self.lower_match_cases(&sv, cc, env, &s2)?;
                }
            }
            base = TypedExpr::scalar(let_in(sv, base.expr, match_expr));
        }

        Ok(base)
    }

    fn lower_compound_assign(
        &mut self,
        lhs_pre: &CstNode,
        op: &str,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se) = lhs_pre.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let Some(se0) = se.child_rule("SimpleExpr0") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let bin_op = match op {
            "+=" => PrimOp::Add,
            "-=" => PrimOp::Sub,
            "*=" => PrimOp::Mul,
            "/=" => PrimOp::Div,
            _ => unreachable!(),
        };
        if se.child_rules("SimpleExprTail").is_empty()
            && let Some(sr) = se0.child_rule("SimpleRef")
            && let Some(id) = sr.child_rule("Id").map(node_id_text)
            && let Some(Binding::MutCell { cell, is_float, .. }) = env.get(&id)
        {
            let cur = prim(PrimOp::RefGet, vec![var(cell)]);
            let combined = if *is_float || rhs.is_float {
                let fop = match op {
                    "+=" => PrimOp::FAdd,
                    "-=" => PrimOp::FSub,
                    "*=" => PrimOp::FMul,
                    "/=" => PrimOp::FDiv,
                    _ => unreachable!(),
                };
                prim(
                    fop,
                    vec![
                        promote_if_needed(cur, *is_float, true),
                        promote_if_needed(rhs.expr, rhs.is_float, true),
                    ],
                )
            } else {
                prim(bin_op, vec![cur, rhs.expr])
            };
            return Ok(TypedExpr::scalar(prim(
                PrimOp::RefSet,
                vec![var(cell), combined],
            )));
        }
        let _ = scope;
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_prefix_expr(
        &mut self,
        pre: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se) = pre.child_rule("SimpleExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let inner = self.lower_simple_expr(se, env, scope)?;
        if let Some(po) = pre.child_rule("PrefixOperator") {
            let op = po.collect_text();
            return Ok(match op.trim() {
                "-" => {
                    if inner.is_float {
                        TypedExpr::float(prim(PrimOp::FNeg, vec![inner.expr]))
                    } else {
                        TypedExpr::scalar(prim(PrimOp::Neg, vec![inner.expr]))
                    }
                }
                "!" => TypedExpr::scalar(if_else(inner.expr, bool_lit(false), bool_lit(true))),
                "~" => TypedExpr::scalar(prim(PrimOp::BitNot, vec![inner.expr])),
                _ => inner,
            });
        }
        Ok(inner)
    }

    fn lower_simple_expr(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(se0) = se.child_rule("SimpleExpr0") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let tails = se.child_rules("SimpleExprTail");

        // Resolve dotted paths cleanly before dispatching calls / field access.
        let mut base_name_parts: Option<Vec<String>> = None;
        if tails.is_empty() {
            return self.lower_simple_expr0(se0, env, scope);
        }

        let mut cur: Option<TypedExpr> = None;
        if let Some(sr) = se0.child_rule("SimpleRef")
            && sr.child_rule("ClassQualifier").is_none()
            && !sr.has_token("this")
            && !sr.has_token("super")
            && let Some(id) = sr.child_rule("Id").map(node_id_text)
        {
            if let Some(b) = env.get(&id) {
                cur = Some(self.eval_binding(b));
            } else if id != "Nil"
                && id != "None"
                && (!self.object_fns.contains(&id)
                    || tails[0].child_rule("ArgumentExprs").is_some())
            {
                base_name_parts = Some(vec![id]);
            }
        }
        if cur.is_none() && base_name_parts.is_none() {
            cur = Some(self.lower_simple_expr0(se0, env, scope)?);
        }

        let mut i = 0;
        while i < tails.len() {
            let t = tails[i];
            if t.has_token("match")
                && let Some(mcs) = t.child_rule("MatchCases")
            {
                let scrut = cur.take().ok_or("match tail on unresolved path")?.expr;
                let sv = self.fresh.fresh("_m");
                let mut s2 = scope.clone();
                s2.insert(sv.clone());
                let mut me = int(0);
                if let Some(cc) = mcs.child_rule("CaseClauses") {
                    me = self.lower_match_cases(&sv, cc, env, &s2)?;
                } else if let Some(ic) = mcs.child_rule("IndentCases")
                    && let Some(cc) = ic.child_rule("CaseClauses")
                {
                    me = self.lower_match_cases(&sv, cc, env, &s2)?;
                }
                cur = Some(TypedExpr::scalar(let_in(sv, scrut, me)));
                i += 1;
                continue;
            }

            if t.has_token(".")
                && let Some(id_n) = t.child_rule("Id")
            {
                let member = node_id_text(id_n);
                if let Some(parts) = &mut base_name_parts {
                    parts.push(member);
                    i += 1;
                    continue;
                }
                let recv = cur.take().ok_or("member access missing receiver")?;
                // Look ahead for ArgumentExprs (method call like s.charAt(i))
                if i + 1 < tails.len()
                    && let Some(args_n) = tails[i + 1].child_rule("ArgumentExprs")
                {
                    let args = self.extract_arg_exprs(args_n, env, scope)?;
                    cur = Some(self.lower_method_call(recv, &member, args));
                    i += 2;
                    continue;
                }
                // Property access (.length, ._1, .toInt, case class field)
                cur = Some(self.lower_property(recv, &member));
                i += 1;
                continue;
            }

            if let Some(args_n) = t.child_rule("ArgumentExprs") {
                let args = self.extract_arg_exprs(args_n, env, scope)?;
                if let Some(parts) = base_name_parts.take() {
                    cur = Some(self.lower_path_call(&parts, args, env));
                } else if let Some(se0_sr) = se0.child_rule("SimpleRef")
                    && tails.len() == 1
                    && let Some(id_n) = se0_sr.child_rule("Id")
                {
                    let raw = node_id_text(id_n);
                    cur = Some(self.lower_path_call(&[raw], args, env));
                } else {
                    let callee = cur.take().ok_or("call missing callee")?;
                    if callee.is_array && args.len() == 1 {
                        cur = Some(TypedExpr::scalar(prim(
                            PrimOp::ArrayGet,
                            vec![callee.expr, args[0].expr.clone()],
                        )));
                    } else {
                        let a_exprs = args.into_iter().map(|a| a.expr).collect();
                        cur = Some(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                            callee.expr,
                            a_exprs,
                        )));
                    }
                }
                i += 1;
                continue;
            }

            if t.child_rule("ExprTypeArgs").is_some() {
                i += 1;
                continue;
            }

            i += 1;
        }

        if let Some(parts) = base_name_parts {
            // Enum nullary constructor or constant value reference (`Color.B`, `RBTree.Leaf`)
            let full = parts.join("__");
            if let Some((cname, tag, arity)) = self
                .known_ctors
                .get(&full)
                .or_else(|| self.known_ctors.get(&clean_sym(&full)))
                .cloned()
                && arity == 0
            {
                return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
            }
            // Cross-module enum value not declared in this file uses deterministic ctor_hash!
            if parts.len() == 2 {
                let tag = self.ctors.get_or_register(&full, 0);
                return Ok(TypedExpr::scalar(make_con(tag, full, Vec::new())));
            }
            if parts.len() == 1 {
                let raw = &parts[0];
                if let Some(b) = env.get(raw) {
                    return Ok(self.eval_binding(b));
                }
            }
            return Ok(TypedExpr::scalar(var(clean_sym(&full))));
        }

        Ok(cur.unwrap_or_else(|| TypedExpr::scalar(unit())))
    }

    fn lower_simple_expr0(
        &mut self,
        se0: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(nb) = se0.child_rule("NewBody") {
            if let Some(ca) = nb.child_rule("ConstrApp") {
                let ty_txt = ca
                    .child_rule("SimpleType1")
                    .map(|n| n.collect_text())
                    .unwrap_or_default();
                let args = if let Some(pa) = ca.child_rule("ParArgumentExprs") {
                    self.extract_parens_exprs(pa, env, scope)?
                } else {
                    Vec::new()
                };
                if ty_txt.starts_with("Array") {
                    let len = args
                        .into_iter()
                        .next()
                        .map(|a| a.expr)
                        .unwrap_or_else(|| int(0));
                    return Ok(TypedExpr::array(prim(PrimOp::ArrayNew, vec![len, int(0)])));
                }
                if let Some((cname, tag, _)) = self.known_ctors.get(&ty_txt).cloned() {
                    return Ok(TypedExpr::scalar(make_con(
                        tag,
                        cname,
                        args.into_iter().map(|a| a.expr).collect(),
                    )));
                }
                return Ok(TypedExpr::scalar(
                    args.into_iter()
                        .next()
                        .map(|a| a.expr)
                        .unwrap_or_else(|| int(1)),
                ));
            }
            return Ok(TypedExpr::scalar(int(1)));
        }

        if let Some(be) = se0.child_rule("BlockExpr") {
            if let Some(cc) = be.child_rule("CaseClauses") {
                return self.lower_case_clauses_fn(cc, env, scope);
            }
            if let Some(bb) = be.child_rule("BraceBlock") {
                if let Some(bs) = bb.child_rule("BraceStats")
                    && let Some(blk) = bs.child_rule("Block")
                {
                    return self.lower_block(blk, env, scope);
                }
                return Ok(TypedExpr::scalar(unit()));
            }
        }

        if let Some(lit) = se0.child_rule("Literal") {
            return lower_literal(lit);
        }

        if se0.has_token("(") {
            if let Some(eip) = se0.child_rule("ExprsInParens") {
                return self.lower_exprs_in_parens_value(eip, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }

        if let Some(sr) = se0.child_rule("SimpleRef")
            && let Some(id) = sr.child_rule("Id").map(node_id_text)
        {
            if id == "Nil" {
                return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
            }
            if id == "None" {
                return Ok(TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new())));
            }
            if let Some(b) = env.get(&id) {
                return Ok(self.eval_binding(b));
            }
            if let Some((cname, tag, 0)) = self.known_ctors.get(&id).cloned() {
                return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
            }
            if self.object_fns.contains(&id)
                && let Some(ref o) = self.current_object
            {
                let sym = clean_sym(&format!("{o}__{id}"));
                return Ok(TypedExpr::scalar(app(sym, Vec::new())));
            }
            return Ok(TypedExpr::scalar(var(clean_sym(&id))));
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

    fn lower_path_call(
        &mut self,
        parts: &[String],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
    ) -> TypedExpr {
        let joined = parts.join(".");
        if joined == "println" || joined == "Console.println" || joined == "Predef.println" {
            let arg_e = match args.into_iter().next() {
                Some(a) if a.is_str => a.expr,
                Some(a) if a.is_float => prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![a.expr])],
                ),
                Some(a) => prim(PrimOp::IntToStr, vec![a.expr]),
                None => str_lit(""),
            };
            return TypedExpr::scalar(rt_println(arg_e, &mut self.fresh));
        }
        if (joined == "scala.math.abs" || joined == "math.abs") && !args.is_empty() {
            let a = args.into_iter().next().unwrap();
            if a.is_float {
                return TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr]));
            }
            let av = self.fresh.fresh("_abs");
            let e = let_in(
                &av,
                a.expr,
                if_else(
                    prim(PrimOp::Lt, vec![var(&av), int(0)]),
                    prim(PrimOp::Neg, vec![var(&av)]),
                    var(&av),
                ),
            );
            return TypedExpr::scalar(e);
        }
        if (joined == "scala.math.round" || joined == "math.round") && !args.is_empty() {
            let a = args.into_iter().next().unwrap();
            let rv = self.fresh.fresh("_rnd");
            let e = let_in(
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
            );
            return TypedExpr::scalar(e);
        }
        if parts.len() == 1 {
            let raw = &parts[0];
            if raw == "Some" && args.len() == 1 {
                return TypedExpr::scalar(make_con(
                    TAG_SOME,
                    "Some",
                    args.into_iter().map(|a| a.expr).collect(),
                ));
            }
            if let Some(Binding::MutCell {
                cell,
                is_array: true,
                ..
            }) = env.get(raw)
                && args.len() == 1
            {
                return TypedExpr::scalar(prim(
                    PrimOp::ArrayGet,
                    vec![prim(PrimOp::RefGet, vec![var(cell)]), args[0].expr.clone()],
                ));
            }
            if let Some(Binding::Val {
                var: v,
                is_array: true,
                ..
            }) = env.get(raw)
                && args.len() == 1
            {
                return TypedExpr::scalar(prim(
                    PrimOp::ArrayGet,
                    vec![var(v), args[0].expr.clone()],
                ));
            }
            if let Some(Binding::Val { var: v, .. }) = env.get(raw) {
                return TypedExpr::scalar(call_closure(
                    var(v),
                    args.into_iter().map(|a| a.expr).collect(),
                ));
            }
            if let Some(Binding::LocalFn {
                sym,
                caps,
                ret_float,
            }) = env.get(raw)
            {
                let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                call_args.extend(args.into_iter().map(|a| a.expr));
                return TypedExpr {
                    expr: app(sym, call_args),
                    is_float: *ret_float,
                    is_array: false,
                    is_str: false,
                };
            }
            if let Some((cname, tag, arity)) = self.known_ctors.get(raw).cloned() {
                self.ctors.get_or_register(&cname, args.len().max(arity));
                return TypedExpr::scalar(make_con(
                    tag,
                    cname,
                    args.into_iter().map(|a| a.expr).collect(),
                ));
            }
            if self.object_fns.contains(raw)
                && let Some(ref o) = self.current_object
            {
                let sym = clean_sym(&format!("{o}__{raw}"));
                let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
                return TypedExpr {
                    expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
                    is_float: ret_f,
                    is_array: false,
                    is_str: false,
                };
            }
        }
        // Qualified enum ctor or cross-object call: `RBTree.Node(...)` or `ScalaLib.runContainersState(...)`
        let full = parts.join("__");
        if parts.len() == 2 {
            let meth = &parts[1];
            // Heuristic: uppercase constructor name like `RBTree.Node` vs lowercase method `ScalaLib.foo`
            if meth.starts_with(|c: char| c.is_ascii_uppercase()) {
                let tag = self.ctors.get_or_register(&full, args.len());
                return TypedExpr::scalar(make_con(
                    tag,
                    full,
                    args.into_iter().map(|a| a.expr).collect(),
                ));
            }
        }
        let sym = clean_sym(&full);
        let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
        TypedExpr {
            expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
            is_float: ret_f,
            is_array: false,
            is_str: false,
        }
    }

    fn lower_method_call(
        &mut self,
        recv: TypedExpr,
        method: &str,
        args: Vec<TypedExpr>,
    ) -> TypedExpr {
        if method == "charAt" && args.len() == 1 {
            return TypedExpr::scalar(prim(
                PrimOp::StrByteAt,
                vec![recv.expr, args[0].expr.clone()],
            ));
        }
        if method == "apply" && recv.is_array && args.len() == 1 {
            return TypedExpr::scalar(prim(
                PrimOp::ArrayGet,
                vec![recv.expr, args[0].expr.clone()],
            ));
        }
        TypedExpr::scalar(recv.expr)
    }

    fn lower_property(&mut self, recv: TypedExpr, prop: &str) -> TypedExpr {
        if prop == "length" {
            return TypedExpr::scalar(if recv.is_array {
                prim(PrimOp::ArrayLen, vec![recv.expr])
            } else {
                prim(PrimOp::StrLen, vec![recv.expr])
            });
        }
        if prop == "toInt" {
            return TypedExpr::scalar(if recv.is_float {
                prim(PrimOp::FloatToInt, vec![recv.expr])
            } else {
                recv.expr
            });
        }
        if prop == "toDouble" {
            return TypedExpr::float(if recv.is_float {
                recv.expr
            } else {
                prim(PrimOp::IntToFloat, vec![recv.expr])
            });
        }
        if prop == "toString" {
            return TypedExpr::text(if recv.is_str {
                recv.expr
            } else if recv.is_float {
                prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![recv.expr])],
                )
            } else {
                prim(PrimOp::IntToStr, vec![recv.expr])
            });
        }
        // Tuple field access `._1` .. `._4`
        if let Some(rest) = prop.strip_prefix('_')
            && let Ok(idx1) = rest.parse::<usize>()
            && (1..=4).contains(&idx1)
        {
            let idx = idx1 - 1;
            let mut alts = Vec::new();
            for (arity, tag, cname) in [
                (2, TAG_TUPLE2, "_Tuple2"),
                (3, TAG_TUPLE3, "_Tuple3"),
                (4, TAG_TUPLE4, "_Tuple4"),
            ] {
                if idx < arity {
                    let binds: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_t")).collect();
                    let body = var(&binds[idx]);
                    alts.push(FrontendAlt {
                        tag,
                        ctor_name: cname.to_owned(),
                        bindings: binds,
                        body,
                    });
                }
            }
            return TypedExpr::scalar(case_expr(recv.expr, alts, None));
        }
        // Case class field access
        if let Some(cands) = self.field_accessors.get(prop) {
            let mut alts = Vec::with_capacity(cands.len());
            for (cname, tag, arity, idx) in cands {
                let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_cf")).collect();
                let body = var(&binds[*idx]);
                alts.push(FrontendAlt {
                    tag: *tag,
                    ctor_name: cname.clone(),
                    bindings: binds,
                    body,
                });
            }
            return TypedExpr::scalar(case_expr(recv.expr, alts, None));
        }
        TypedExpr::scalar(recv.expr)
    }

    fn lower_exprs_in_parens_value(
        &mut self,
        eip: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = self.extract_expr_in_parens_items(eip, env, scope)?;
        match items.len() {
            0 => Ok(TypedExpr::scalar(unit())),
            1 => Ok(items.into_iter().next().unwrap()),
            n => {
                let (tag, cname) = match n {
                    2 => (TAG_TUPLE2, "_Tuple2"),
                    3 => (TAG_TUPLE3, "_Tuple3"),
                    4 => (TAG_TUPLE4, "_Tuple4"),
                    other => {
                        let name = format!("_Tuple{other}");
                        let tag = self.ctors.get_or_register(&name, other);
                        return Ok(TypedExpr::scalar(make_con(
                            tag,
                            name,
                            items.into_iter().map(|i| i.expr).collect(),
                        )));
                    }
                };
                Ok(TypedExpr::scalar(make_con(
                    tag,
                    cname,
                    items.into_iter().map(|i| i.expr).collect(),
                )))
            }
        }
    }

    fn extract_arg_exprs(
        &mut self,
        args_node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        if let Some(pa) = args_node.child_rule("ParArgumentExprs") {
            return self.extract_parens_exprs(pa, env, scope);
        }
        Ok(Vec::new())
    }

    fn extract_parens_exprs(
        &mut self,
        pa: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        if let Some(eip) = pa.child_rule("ExprsInParens") {
            return self.extract_expr_in_parens_items(eip, env, scope);
        }
        Ok(Vec::new())
    }

    fn extract_expr_in_parens_items(
        &mut self,
        eip: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let mut out = Vec::new();
        for item in eip.child_rules("ExprInParens") {
            if let Some(e) = item.child_rule("Expr") {
                out.push(self.lower_expr(e, env, scope)?);
            } else if let Some(pf) = item.child_rule("PostfixExpr")
                && let Some(inf) = pf.child_rule("InfixExpr")
            {
                out.push(self.lower_infix_expr(inf, env, scope)?);
            }
        }
        Ok(out)
    }

    fn lower_colon_arg(
        &mut self,
        ca: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(b) = ca.child_rule("Body") {
            return self.lower_body(b, env, scope);
        }
        if let Some(blk) = ca.child_rule("Block") {
            return self.lower_block(blk, env, scope);
        }
        if let Some(cc) = ca.child_rule("CaseClauses") {
            return self.lower_case_clauses_fn(cc, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_case_clauses_fn(
        &mut self,
        cc: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let sv = self.fresh.fresh("_arg");
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let body = self.lower_match_cases(&sv, cc, env, &s2)?;
        Ok(TypedExpr::scalar(self.lift_closure(vec![sv], body, scope)))
    }

    fn lower_match_cases(
        &mut self,
        sv: &str,
        cc: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut clauses = Vec::new();
        collect_list_nodes(cc, "CaseClause", "CaseMore", "CaseClauses", &mut clauses);
        let mut arms = Vec::with_capacity(clauses.len());
        for cl in clauses {
            arms.push(self.build_case_arm(cl, env)?);
        }
        let empty_pat_env = BTreeMap::new();
        Ok(compile_pat_arms(
            sv,
            arms,
            &empty_pat_env,
            scope,
            &mut self.fresh,
        ))
    }

    fn build_case_arm(
        &mut self,
        cl: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<PatArm<'static>, String> {
        let pat = if let Some(pn) = cl.child_rule("Pattern") {
            self.lower_pattern(pn)?
        } else {
            Pat::Wild
        };
        let cb_cloned = cl.child_rule("CaseBody").cloned();
        let body_cloned = cl.child_rule("Body").cloned();
        let outer_env = env.clone();
        let ctors_snapshot = self.ctors.clone();
        let fields_snapshot = self.field_accessors.clone();
        let known_snapshot = self.known_ctors.clone();
        let ret_float_snapshot = self.fn_ret_float.clone();
        let obj_snapshot = self.current_object.clone();
        let obj_fns_snapshot = self.object_fns.clone();

        let guard_node = cl
            .child_rule("Guard")
            .and_then(|g| g.child_rule("PostfixExpr"))
            .and_then(|pf| pf.child_rule("InfixExpr"))
            .cloned();

        let guard_cb = guard_node.map(|gn| {
            let oe = outer_env.clone();
            let cs = ctors_snapshot.clone();
            let fs = fields_snapshot.clone();
            let ks = known_snapshot.clone();
            let rf = ret_float_snapshot.clone();
            let ob = obj_snapshot.clone();
            let obf = obj_fns_snapshot.clone();
            Box::new(
                move |p_env: &BTreeMap<String, String>,
                      p_scope: &BTreeSet<String>,
                      fr: &mut Fresh| {
                    let mut sub = LowerCtx {
                        ctors: cs,
                        funcs: Vec::new(),
                        fresh: fr.clone(),
                        field_accessors: fs,
                        known_ctors: ks,
                        fn_ret_float: rf,
                        current_object: ob,
                        object_fns: obf,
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
                    let res = sub.lower_infix_expr(&gn, &env2, p_scope);
                    *fr = sub.fresh;
                    res.map(|t| t.expr).unwrap_or_else(|_| bool_lit(false))
                },
            )
                as Box<
                    dyn FnOnce(
                        &BTreeMap<String, String>,
                        &BTreeSet<String>,
                        &mut Fresh,
                    ) -> FrontendExpr,
                >
        });

        Ok((
            pat,
            guard_cb,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = LowerCtx {
                    ctors: ctors_snapshot,
                    funcs: Vec::new(),
                    fresh: fr.clone(),
                    field_accessors: fields_snapshot,
                    known_ctors: known_snapshot,
                    fn_ret_float: ret_float_snapshot,
                    current_object: obj_snapshot,
                    object_fns: obj_fns_snapshot,
                    entry_target: None,
                };
                let mut env2 = outer_env;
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
                let expr = if let Some(ref cb) = cb_cloned {
                    let mut all_stats = Vec::new();
                    if let Some(ib) = cb.child_rule("IndentBlock")
                        && let Some(blk) = ib.child_rule("Block")
                    {
                        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
                    }
                    if let Some(blk) = cb.child_rule("Block") {
                        collect_list_nodes(blk, "BlockStat", "BlockMore", "Block", &mut all_stats);
                    }
                    if all_stats.is_empty() {
                        unit()
                    } else {
                        sub.lower_block_stats(&all_stats, &env2, p_scope)
                            .map(|t| t.expr)
                            .unwrap_or_else(|_| unit())
                    }
                } else if let Some(ref bn) = body_cloned {
                    sub.lower_body(bn, &env2, p_scope)
                        .map(|t| t.expr)
                        .unwrap_or_else(|_| unit())
                } else {
                    unit()
                };
                *fr = sub.fresh;
                expr
            }),
        ))
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        let p1s = pn.child_rules("Pattern1");
        let mut iter = p1s.into_iter().map(|p1| self.lower_pattern1(p1));
        let first = iter.next().transpose()?.unwrap_or(Pat::Wild);
        iter.try_fold(first, |acc, next| {
            Ok(Pat::Or(Box::new(acc), Box::new(next?)))
        })
    }

    fn lower_pattern1(&mut self, p1: &CstNode) -> Result<Pat, String> {
        if let Some(pv) = p1.child_rule("PatVar") {
            let txt = pv.collect_text();
            return Ok(if txt == "_" { Pat::Wild } else { Pat::Var(txt) });
        }
        if let Some(p2) = p1.child_rule("Pattern2") {
            return self.lower_pattern2(p2);
        }
        if let Some(tok) = p1.child_rules("IntegerLiteral").into_iter().next()
            && let Ok(v) = parse_int_text(&tok.text)
        {
            return Ok(Pat::Int(v));
        }
        Ok(Pat::Wild)
    }

    fn lower_pattern2(&mut self, p2: &CstNode) -> Result<Pat, String> {
        let ip = p2
            .child_rule("InfixPattern")
            .ok_or("Pattern2 missing InfixPattern")?;
        let inner = self.lower_infix_pattern(ip)?;
        if p2.has_token("@")
            && let Some(id_n) = p2.child_rule("Id")
        {
            return Ok(Pat::As(node_id_text(id_n), Box::new(inner)));
        }
        Ok(inner)
    }

    fn lower_infix_pattern(&mut self, ip: &CstNode) -> Result<Pat, String> {
        let sps = ip.child_rules("SimplePattern");
        let ops = ip.child_rules("InfixOp");
        if ops.is_empty() {
            return match sps.first() {
                Some(sp) => self.lower_simple_pattern(sp),
                None => Ok(Pat::Wild),
            };
        }
        let mut pats: Vec<Pat> = sps
            .into_iter()
            .map(|sp| self.lower_simple_pattern(sp))
            .collect::<Result<Vec<_>, _>>()?;
        // Infix pattern like `q :: rest` (right-associative `::`)
        let mut cur = pats.pop().unwrap_or(Pat::Wild);
        while let Some(lhs) = pats.pop() {
            cur = Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![lhs, cur],
            };
        }
        Ok(cur)
    }

    fn lower_simple_pattern(&mut self, sp: &CstNode) -> Result<Pat, String> {
        if let Some(lit) = sp.child_rule("Literal") {
            let te = lower_literal(lit)?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if sp.has_token("(") {
            if let Some(tps) = sp.child_rule("TuplePatterns") {
                let items: Vec<Pat> = tps
                    .child_rules("TuplePattern")
                    .into_iter()
                    .filter_map(|tp| tp.child_rule("Pattern"))
                    .map(|p| self.lower_pattern(p))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(match items.len() {
                    0 => Pat::Wild,
                    1 => items.into_iter().next().unwrap(),
                    n => {
                        let (tag, cname) = match n {
                            2 => (TAG_TUPLE2, "_Tuple2"),
                            3 => (TAG_TUPLE3, "_Tuple3"),
                            4 => (TAG_TUPLE4, "_Tuple4"),
                            k => {
                                let nm = format!("_Tuple{k}");
                                let t = self.ctors.get_or_register(&nm, k);
                                return Ok(Pat::Con {
                                    ctor: nm,
                                    tag: t,
                                    args: items,
                                });
                            }
                        };
                        Pat::Con {
                            ctor: cname.to_owned(),
                            tag,
                            args: items,
                        }
                    }
                });
            }
            return Ok(Pat::Wild);
        }
        if let Some(sp1) = sp.child_rule("SimplePattern1") {
            let mut parts = Vec::new();
            if let Some(sr) = sp1.child_rule("SimpleRef")
                && let Some(id) = sr.child_rule("Id")
            {
                parts.push(node_id_text(id));
            }
            for id in sp1.child_rules("Id") {
                parts.push(node_id_text(id));
            }
            let arg_pats: Vec<Pat> = if let Some(ap) = sp.child_rule("ArgumentPatterns")
                && let Some(ps) = ap.child_rule("Patterns")
            {
                ps.child_rules("PatternItem")
                    .into_iter()
                    .filter_map(|pi| pi.child_rule("Pattern"))
                    .map(|p| self.lower_pattern(p))
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                Vec::new()
            };
            let has_args = sp.child_rule("ArgumentPatterns").is_some();
            if parts.len() == 1 && !has_args {
                let name = &parts[0];
                if name == "Nil" {
                    return Ok(Pat::Con {
                        ctor: "Nil".to_owned(),
                        tag: TAG_NIL,
                        args: Vec::new(),
                    });
                }
                if name == "None" {
                    return Ok(Pat::Con {
                        ctor: "None".to_owned(),
                        tag: TAG_NONE,
                        args: Vec::new(),
                    });
                }
                if let Some((cname, tag, _)) = self.known_ctors.get(name).cloned() {
                    return Ok(Pat::Con {
                        ctor: cname,
                        tag,
                        args: Vec::new(),
                    });
                }
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    let tag = self.ctors.get_or_register(name, 0);
                    return Ok(Pat::Con {
                        ctor: name.clone(),
                        tag,
                        args: Vec::new(),
                    });
                }
                return Ok(Pat::Var(name.clone()));
            }
            let full = parts.join("__");
            if parts.len() == 1 && full == "Some" {
                return Ok(Pat::Con {
                    ctor: "Some".to_owned(),
                    tag: TAG_SOME,
                    args: arg_pats,
                });
            }
            let (cname, tag) = if let Some((cn, t, _)) = self.known_ctors.get(&full).cloned() {
                (cn, t)
            } else {
                let t = self.ctors.get_or_register(&full, arg_pats.len());
                (full, t)
            };
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: arg_pats,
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
        let mut bound: BTreeSet<String> = params.iter().cloned().collect();
        let _ = &mut bound;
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

fn scala_op_spec(op: &str) -> (u8, bool) {
    let right = op.ends_with(':');
    let prec = if op == "||" {
        2
    } else if op == "&&" {
        3
    } else if op == "|" {
        4
    } else if op == "^" {
        5
    } else if op == "&" {
        6
    } else if op == "==" || op == "!=" {
        7
    } else if op.starts_with('<') || op.starts_with('>') {
        8
    } else if op == "::" || op.starts_with(':') {
        9
    } else if op.starts_with('+') || op.starts_with('-') {
        10
    } else if op.starts_with('*') || op.starts_with('/') || op.starts_with('%') {
        11
    } else {
        1
    };
    (prec, right)
}

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

fn combine_infix(l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
    match op {
        "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
        "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
        "::" => TypedExpr::scalar(make_con(TAG_CONS, "_Cons", vec![l.expr, r.expr])),
        "+" if l.is_str || r.is_str => {
            let ls = if l.is_str {
                l.expr
            } else if l.is_float {
                prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![l.expr])],
                )
            } else {
                prim(PrimOp::IntToStr, vec![l.expr])
            };
            let rs = if r.is_str {
                r.expr
            } else if r.is_float {
                prim(
                    PrimOp::IntToStr,
                    vec![prim(PrimOp::FloatToInt, vec![r.expr])],
                )
            } else {
                prim(PrimOp::IntToStr, vec![r.expr])
            };
            TypedExpr::text(prim(PrimOp::Append, vec![ls, rs]))
        }
        "+" | "-" | "*" | "/" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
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
                expr: prim(prim_op, vec![le, re]),
                is_float: is_f,
                is_array: false,
                is_str: false,
            }
        }
        "%" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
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
            TypedExpr::scalar(prim(prim_op, vec![le, re]))
        }
        "&" => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![l.expr, r.expr])),
        "|" => TypedExpr::scalar(prim(PrimOp::BitOr, vec![l.expr, r.expr])),
        "^" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![l.expr, r.expr])),
        "<<" => TypedExpr::scalar(prim(PrimOp::Shl, vec![l.expr, r.expr])),
        ">>" => TypedExpr::scalar(prim(PrimOp::AShr, vec![l.expr, r.expr])),
        ">>>" => TypedExpr::scalar(prim(PrimOp::LShr, vec![l.expr, r.expr])),
        _ => TypedExpr::scalar(l.expr),
    }
}

fn lower_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    let txt = lit.collect_text();
    let trimmed = txt.trim();
    if trimmed == "true" {
        return Ok(TypedExpr::scalar(bool_lit(true)));
    }
    if trimmed == "false" {
        return Ok(TypedExpr::scalar(bool_lit(false)));
    }
    if trimmed == "null" {
        return Ok(TypedExpr::scalar(int(0)));
    }
    if let Some(tok) = find_token_kind(lit, "FloatingPointLiteral") {
        let neg = trimmed.starts_with('-');
        let clean: String = tok
            .text
            .chars()
            .filter(|c| *c != '_' && !matches!(c, 'f' | 'F' | 'd' | 'D'))
            .collect();
        let v: f64 = clean
            .parse()
            .map_err(|e| format!("invalid float literal '{trimmed}': {e}"))?;
        return Ok(TypedExpr::float(float_lit(if neg { -v } else { v })));
    }
    if let Some(tok) = find_token_kind(lit, "IntegerLiteral") {
        let neg = trimmed.starts_with('-');
        let v = parse_int_text(&tok.text)?;
        return Ok(TypedExpr::scalar(int(if neg { -v } else { v })));
    }
    if let Some(tok) = find_token_kind(lit, "CharacterLiteral") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let decoded = unescape_string(inner);
        let code = decoded.chars().next().map(|c| c as i64).unwrap_or(0);
        return Ok(TypedExpr::scalar(int(code)));
    }
    if let Some(tok) = find_token_kind(lit, "StringLiteral") {
        let s = if let Some(inner) = tok
            .text
            .strip_prefix("\"\"\"")
            .and_then(|x| x.strip_suffix("\"\"\""))
        {
            inner.to_owned()
        } else if let Some(inner) = tok.text.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            unescape_string(inner)
        } else {
            tok.text.clone()
        };
        return Ok(TypedExpr::text(str_lit(s)));
    }
    Ok(TypedExpr::scalar(int(0)))
}

fn find_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for c in &n.children {
        if let Some(hit) = find_token_kind(c, kind) {
            return Some(hit);
        }
    }
    None
}

fn parse_int_text(s: &str) -> Result<i64, String> {
    let clean: String = s
        .chars()
        .filter(|c| *c != '_' && !matches!(c, 'l' | 'L'))
        .collect();
    if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        i64::from_str_radix(hex, 16).map_err(|e| format!("bad hex '{s}': {e}"))
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        i64::from_str_radix(bin, 2).map_err(|e| format!("bad bin '{s}': {e}"))
    } else {
        clean
            .parse::<i64>()
            .map_err(|e| format!("bad int '{s}': {e}"))
    }
}

fn is_float_type_text(ty: &str) -> bool {
    let t = ty.trim();
    t == "Double" || t == "Float" || t == "scala.Double" || t == "scala.Float"
}

fn node_id_text(id: &CstNode) -> String {
    let t = id.collect_text();
    let trimmed = t.trim();
    trimmed
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(trimmed)
        .to_owned()
}

fn stat_has_keyword(n: &CstNode, kw: &str) -> bool {
    n.children.iter().any(|c| c.is_token && c.text == kw)
}

/// Collect `Item` nodes from recursive PEG list rules like `TopStats <- TopStat TopMore*` / `Block <- BlockStat BlockMore*`.
/// The declaration node to report: the first rule child that is not an annotation or modifier.
fn decl_node(node: &CstNode) -> &CstNode {
    node.children
        .iter()
        .find(|ch| !ch.is_token && !matches!(ch.kind.as_str(), "Annotations" | "Modifiers"))
        .unwrap_or(node)
}

/// `class`, `trait` and `enum` only register constructors; one with body definitions
/// (anything but `case`, `import` or `end` in its template) is unsupported (ADR 0051).
fn ensure_registration_only(cd: &CstNode) -> Result<(), String> {
    let mut tstats = Vec::new();
    if let Some(tmpl) = cd.child_rule("Template")
        && let Some(tb) = tmpl.child_rule("TemplateBody")
    {
        for ts in tb.child_rules("TemplateStats") {
            collect_list_nodes(
                ts,
                "TemplateStat",
                "TemplateMore",
                "TemplateStats",
                &mut tstats,
            );
        }
    }
    let has_defs = tstats.iter().any(|ts| {
        ts.child_rule("EnumCase").is_none()
            && ts.child_rule("Import").is_none()
            && ts.child_rule("EndMarker").is_none()
    });
    if has_defs {
        Err(unsupported_declaration(cd))
    } else {
        Ok(())
    }
}

fn collect_list_nodes<'a>(
    node: &'a CstNode,
    item_kind: &str,
    more_kind: &str,
    self_kind: &str,
    out: &mut Vec<&'a CstNode>,
) {
    for ch in &node.children {
        if ch.kind == item_kind {
            out.push(ch);
        } else if ch.kind == more_kind {
            for mch in &ch.children {
                if mch.kind == item_kind {
                    out.push(mch);
                }
            }
        } else if ch.kind == self_kind {
            collect_list_nodes(ch, item_kind, more_kind, self_kind, out);
        }
    }
}

fn extract_cls_param_names(cc: &CstNode) -> Vec<String> {
    let mut names = Vec::new();
    for cp in cc.find_all("ClsParam") {
        if let Some(p) = cp.child_rule("Param")
            && let Some(id) = p.child_rule("Id")
        {
            names.push(node_id_text(id));
        }
    }
    names
}

fn extract_def_params(dpc: &CstNode) -> Vec<(String, bool, bool)> {
    let mut out = Vec::new();
    for dp in dpc.find_all("DefTermParam") {
        if let Some(p) = dp.child_rule("Param")
            && let Some(id) = p.child_rule("Id")
        {
            let name = node_id_text(id);
            let ty_txt = p
                .child_rule("ParamType")
                .map(|pt| pt.collect_text())
                .unwrap_or_default();
            let is_flt = is_float_type_text(&ty_txt);
            let is_arr = ty_txt.contains("Array[");
            out.push((name, is_flt, is_arr));
        }
    }
    out
}

fn extract_fun_param_names(fp: &CstNode) -> Vec<String> {
    if let Some(bs) = fp.child_rule("Bindings") {
        let mut out = Vec::new();
        for b in bs.find_all("Binding") {
            if let Some(id) = b.child_rule("Id") {
                out.push(node_id_text(id));
            } else if b.has_token("_") {
                out.push("_".to_owned());
            }
        }
        return out;
    }
    if let Some(id) = fp.child_rule("Id") {
        return vec![node_id_text(id)];
    }
    if fp.has_token("_") {
        return vec!["_".to_owned()];
    }
    Vec::new()
}
