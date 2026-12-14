//! CST -> `FrontendCoreModule` lowering for Haskell 2010 via `libpeghs` (`Haskell.hpeg`).

use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, float_lit, if_else, int, let_in,
    make_con, make_mimoid_entry, make_module, prim, rt_println, simple_fn, str_lit, throw_expr,
    try_catch, unescape_string, unit, var,
};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

const HASKELL_GRAMMAR: &str = include_str!("../grammar/Haskell.hpeg");
const HASKELL_TRIVIA: &[&str] = &["Ws", "Comment"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_LCONS: u32 = 102;
const TAG_NOTHING: u32 = 103;
const TAG_JUST: u32 = 104;
const TAG_TUPLE2: u32 = 105;
const TAG_TUPLE3: u32 = 106;
const TAG_TUPLE4: u32 = 107;
const TAG_LEFT: u32 = 108;
const TAG_RIGHT: u32 = 109;
const TAG_SM_NODE: u32 = 110;
const TAG_ERROR_CALL: u32 = 111;

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(HASKELL_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Haskell grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, HASKELL_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

pub fn parse_module(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, HASKELL_TRIVIA)?.cst)
}

/// Type-checks one source file with the base library modules it imports, then lowers it
/// (ADR 0049).
pub fn compile_source(
    path: &Path,
    source: &str,
    is_entry: bool,
) -> Result<FrontendCoreModule, String> {
    crate::program::check_program(&[(path.to_path_buf(), source.to_owned())])?;
    lower_untyped(path, source, is_entry)
}

/// Lowers one source file without type information.
pub(crate) fn lower_untyped(
    path: &Path,
    source: &str,
    is_entry: bool,
) -> Result<FrontendCoreModule, String> {
    let cst = grammar()?.parse_cst(source, HASKELL_TRIVIA)?.cst;
    let mod_stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Main");
    let mut ctx = LowerCtx::new(clean_hs_sym(mod_stem));
    ctx.lower_module(&cst, is_entry)?;
    let shared = ctx.shared.borrow();
    if !shared.errors.is_empty() {
        return Err(shared.errors.join("\n"));
    }
    Ok(make_module(
        "haskell",
        shared.ctors.clone(),
        shared.funcs.clone(),
    ))
}

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
        is_str: bool,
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
    is_state: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: false,
            is_state: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_str: false,
            is_state: false,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: true,
            is_state: false,
        }
    }

    fn state_val(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_str: false,
            is_state: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct FnSig {
    param_is_float: Vec<bool>,
    param_is_string: Vec<bool>,
    ret_is_float: bool,
    ret_is_state: bool,
    ret_is_parser: bool,
}

/// The value of a `do` binding `p <- e` (see `LowerCtx::do_pat_binding`).
struct DoPatBinding {
    bv: String,
    env: BTreeMap<String, Binding>,
    scope: BTreeSet<String>,
    /// The pattern still to match and its variables with their fresh names.
    matcher: Option<(Pat, Vec<(String, String)>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MonadMode {
    Io,
    State,
    Parser,
}

struct SharedState {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    eta_cache: BTreeMap<String, String>,
    rt_emitted: BTreeSet<String>,
    /// Name-resolution and unsupported-builtin errors (ADR 0049 I2), reported after lowering.
    errors: Vec<String>,
    imports: UserImports,
    /// Record field names of each constructor, in declaration order (ADR 0048).
    ctor_fields: BTreeMap<String, Vec<String>>,
}

#[derive(Clone)]
struct LowerCtx {
    shared: Rc<RefCell<SharedState>>,
    fn_sigs: BTreeMap<String, FnSig>,
    /// Top-level fns: `raw -> (sym, arity, is_pub)`
    mod_fns: BTreeMap<String, (String, usize, bool)>,
    mod_name: String,
    monad_mode: MonadMode,
    exports: Option<BTreeSet<String>>,
    entry_target: Option<String>,
    /// Import qualifiers (`as` names and module names) whose qualified names resolve to
    /// the unqualified name (ADR 0048).
    qual_aliases: BTreeSet<String>,
    /// The qualifiers of those imports that name library modules (ADR 0049).
    lib_quals: BTreeSet<String>,
}

impl LowerCtx {
    fn new(mod_name: String) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("Cons", TAG_CONS, 2);
        ctors.register_fixed("_LCons", TAG_LCONS, 2);
        ctors.register_fixed("Nothing", TAG_NOTHING, 0);
        ctors.register_fixed("Just", TAG_JUST, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);
        ctors.register_fixed("Left", TAG_LEFT, 1);
        ctors.register_fixed("Right", TAG_RIGHT, 1);
        ctors.register_fixed("_SMNode", TAG_SM_NODE, 4);
        ctors.register_fixed("ErrorCall", TAG_ERROR_CALL, 1);

        let mut known_ctors = BTreeMap::new();
        known_ctors.insert("Nothing".to_owned(), ("Nothing".to_owned(), TAG_NOTHING, 0));
        known_ctors.insert("Just".to_owned(), ("Just".to_owned(), TAG_JUST, 1));
        known_ctors.insert("Left".to_owned(), ("Left".to_owned(), TAG_LEFT, 1));
        known_ctors.insert("Right".to_owned(), ("Right".to_owned(), TAG_RIGHT, 1));
        known_ctors.insert(
            "ErrorCall".to_owned(),
            ("ErrorCall".to_owned(), TAG_ERROR_CALL, 1),
        );

        Self {
            shared: Rc::new(RefCell::new(SharedState {
                ctors,
                funcs: Vec::new(),
                fresh: Fresh::default(),
                known_ctors,
                eta_cache: BTreeMap::new(),
                rt_emitted: BTreeSet::new(),
                errors: Vec::new(),
                imports: UserImports::default(),
                ctor_fields: BTreeMap::new(),
            })),
            fn_sigs: BTreeMap::new(),
            mod_fns: BTreeMap::new(),
            mod_name,
            monad_mode: MonadMode::Io,
            exports: None,
            entry_target: None,
            qual_aliases: BTreeSet::new(),
            lib_quals: BTreeSet::new(),
        }
    }

    fn fresh_name(&self, prefix: &str) -> String {
        self.shared.borrow_mut().fresh.fresh(prefix)
    }

    fn register_ctor(&self, raw: &str, arity: usize) -> u32 {
        let mut st = self.shared.borrow_mut();
        let tag = st.ctors.get_or_register(raw, arity);
        st.known_ctors
            .insert(raw.to_owned(), (raw.to_owned(), tag, arity));
        tag
    }

    fn lookup_ctor(&self, raw: &str) -> Option<(String, u32, usize)> {
        self.shared.borrow().known_ctors.get(raw).cloned()
    }

    fn fn_sym(&self, raw: &str, is_pub: bool) -> String {
        if raw == "main" || !is_pub {
            clean_hs_sym(&format!("{}__{raw}", self.mod_name))
        } else {
            clean_hs_sym(raw)
        }
    }

    /// Resolves a qualified name (`P.negate`, `P..`) to the name in the module it is
    /// qualified with. Every module is linked by unqualified names, so this drops the
    /// qualifier of an imported module (ADR 0048).
    ///
    /// Constructors and record fields lose the qualifier of any import. A qualified
    /// variable or operator keeps it here: one qualified with a user module resolves in
    /// `UserImports::resolve`, and one qualified with a library module matches builtins by
    /// its base name (`builtin_name`). Either way an unknown qualified name stays an
    /// `unknown function` error (ADR 0049 I2).
    fn resolve_qual(&self, raw: &str) -> String {
        match split_qual(raw) {
            Some((q, name)) if self.qual_aliases.contains(q) && is_ctor_name(name) => {
                name.to_owned()
            }
            _ => raw.to_owned(),
        }
    }

    /// The name a builtin is matched by: a variable or operator qualified with a library
    /// module (other than the literally matched `Data.Map`, `Data.Map.Strict`, `Data.Set`)
    /// without its qualifier.
    fn builtin_name(&self, raw: &str) -> String {
        match split_qual(raw) {
            Some((q, name)) if self.lib_quals.contains(q) => name.to_owned(),
            _ => raw.to_owned(),
        }
    }

    /// A record field name, which loses the qualifier of any import.
    fn field_name(&self, raw: &str) -> String {
        match split_qual(raw) {
            Some((q, name)) if self.qual_aliases.contains(q) => name.to_owned(),
            _ => raw.to_owned(),
        }
    }

    fn qname(&self, qn: &CstNode) -> String {
        self.resolve_qual(&clean_hs_name(qn))
    }

    fn is_exported(&self, raw: &str) -> bool {
        if raw == "main" {
            return false;
        }
        match &self.exports {
            None => true,
            Some(set) => set.contains(raw),
        }
    }

    fn lower_module(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        if let Some(mid) = root.child_rule("ModId") {
            self.mod_name = clean_hs_sym(&mid.collect_text());
        }
        if let Some(el) = root.child_rule("ExportList") {
            let mut ex = BTreeSet::new();
            for ei in el.child_rules("ExportItem") {
                if let Some(qn) = ei.child_rule("QName") {
                    ex.insert(clean_hs_name(qn));
                }
            }
            self.exports = Some(ex);
        }

        let Some(blk) = root.child_rule("Block") else {
            return Ok(());
        };
        let top_decls = blk.child_rules("TopDecl");
        check_reserved_names(blk)?;
        self.shared.borrow_mut().imports = UserImports::collect(&top_decls);
        self.qual_aliases = top_decls
            .iter()
            .filter_map(|td| td.child_rule("ImportDecl"))
            .flat_map(import_qualifiers)
            .collect();
        self.lib_quals = top_decls
            .iter()
            .filter_map(|td| td.child_rule("ImportDecl"))
            .filter(|imp| {
                imp.child_rule("ModId")
                    .is_some_and(|m| is_library_module(m.collect_text().trim()))
            })
            .flat_map(import_qualifiers)
            .collect();

        // Flatten top-level decls + instance method decls.
        let mut all_decls: Vec<&CstNode> = Vec::new();
        for td in &top_decls {
            if let Some(dd) = td.child_rule("DataDecl") {
                self.register_data_or_newtype(dd);
            } else if let Some(nd) = td.child_rule("NewtypeDecl") {
                self.register_data_or_newtype(nd);
            } else if let Some(id) = td.child_rule("InstanceDecl") {
                if let Some(ib) = id.child_rule("InstBody")
                    && let Some(ba) = ib.child_rule("BlockAfter")
                {
                    for sub_td in ba.child_rules("TopDecl") {
                        all_decls.push(sub_td);
                    }
                }
            } else {
                all_decls.push(td);
            }
        }

        // Pass 1: type signatures + arities.
        for td in &all_decls {
            if let Some(ts) = td.child_rule("TypeSig") {
                let sig = parse_fn_sig(ts.child_rule("TypeExpr"));
                for vn in ts.child_rules("VarName") {
                    let raw = clean_hs_name(vn);
                    let is_pub = self.is_exported(&raw);
                    let sym = self.fn_sym(&raw, is_pub);
                    let arity = sig.param_is_float.len();
                    self.fn_sigs.insert(raw.clone(), sig.clone());
                    self.mod_fns.insert(raw, (sym, arity, is_pub));
                }
            } else if let Some(fb) = td.child_rule("FunBind")
                && let Some((raw, arity)) = funbind_head_and_arity(fb)
            {
                let is_pub = self.is_exported(&raw);
                let sym = self.fn_sym(&raw, is_pub);
                if let Some(entry) = self.mod_fns.get_mut(&raw) {
                    entry.1 = arity;
                } else {
                    self.mod_fns.insert(raw, (sym, arity, is_pub));
                }
            }
        }

        // Pass 2: group consecutive FunBind clauses with same head and lower.
        let mut idx = 0;
        while idx < all_decls.len() {
            if let Some(fb) = all_decls[idx].child_rule("FunBind")
                && let Some((head, arity)) = funbind_head_and_arity(fb)
            {
                let mut group = vec![fb];
                idx += 1;
                while idx < all_decls.len() {
                    if let Some(fb2) = all_decls[idx].child_rule("FunBind")
                        && funbind_head_and_arity(fb2).is_some_and(|(h2, _)| h2 == head)
                    {
                        group.push(fb2);
                        idx += 1;
                    } else {
                        break;
                    }
                }
                self.lower_top_fn_group(&head, arity, &group, is_entry)?;
                continue;
            }
            idx += 1;
        }

        if is_entry && let Some(ref target) = self.entry_target {
            let mut st = self.shared.borrow_mut();
            if !st.funcs.iter().any(|f| f.name == "mimoid_entry") {
                st.funcs.push(make_mimoid_entry(target));
            }
        }
        Ok(())
    }

    fn register_data_or_newtype(&mut self, decl: &CstNode) {
        for cd in decl.child_rules("ConDef") {
            let Some(cid) = cd.child_rule("ConId") else {
                continue;
            };
            let cname = cid.collect_text().trim().to_owned();
            let fds = cd.child_rules("FieldDecl");
            let arity = if !fds.is_empty() {
                fds.iter().map(|fd| fd.child_rules("VarId").len()).sum()
            } else {
                cd.child_rules("ArgType").len()
            };
            let tag = self.register_ctor(&cname, arity);
            if !fds.is_empty() {
                let names = fds
                    .iter()
                    .flat_map(|fd| fd.child_rules("VarId"))
                    .map(|v| v.collect_text().trim().to_owned())
                    .collect();
                self.shared
                    .borrow_mut()
                    .ctor_fields
                    .insert(cname.clone(), names);
            }
            // Generate record field selector functions if record syntax is used.
            let mut field_idx = 0usize;
            for fd in fds {
                for vid in fd.child_rules("VarId") {
                    let fname = vid.collect_text().trim().to_owned();
                    let sym = self.fn_sym(&fname, self.is_exported(&fname));
                    let arg_v = self.fresh_name("_rec");
                    let mut bindings = Vec::with_capacity(arity);
                    let mut pick_v = String::new();
                    for j in 0..arity {
                        let bv = self.fresh_name(&format!("_f{j}"));
                        if j == field_idx {
                            pick_v = bv.clone();
                        }
                        bindings.push(bv);
                    }
                    let body = case_expr(
                        var(&arg_v),
                        vec![FrontendAlt {
                            tag,
                            ctor_name: cname.clone(),
                            bindings,
                            body: var(&pick_v),
                        }],
                        None,
                    );
                    self.mod_fns.insert(fname, (sym.clone(), 1, true));
                    self.shared
                        .borrow_mut()
                        .funcs
                        .push(simple_fn(sym, false, vec![arg_v], body));
                    field_idx += 1;
                }
            }
        }
    }

    fn lower_top_fn_group(
        &mut self,
        head: &str,
        clause_arity: usize,
        clauses: &[&CstNode],
        is_entry: bool,
    ) -> Result<(), String> {
        let sig = self.fn_sigs.get(head).cloned().unwrap_or_default();
        let (sym, _, is_pub) = self.mod_fns.get(head).cloned().unwrap_or_else(|| {
            (
                self.fn_sym(head, self.is_exported(head)),
                clause_arity,
                true,
            )
        });

        let mut pvars = Vec::with_capacity(clause_arity);
        let mut scope = BTreeSet::new();
        for i in 0..clause_arity {
            let pv = self.fresh_name(&format!("_{}_p{i}", clean_hs_sym(head)));
            scope.insert(pv.clone());
            pvars.push(pv);
        }

        let prev_mode = self.monad_mode;
        self.monad_mode = if sig.ret_is_state {
            MonadMode::State
        } else if sig.ret_is_parser {
            MonadMode::Parser
        } else {
            MonadMode::Io
        };

        // If any parameter is typed `String` (and not main), unpack StrLit -> List Char at entry.
        let body = self.lower_clause_list(
            clauses,
            &pvars,
            &sig.param_is_float,
            &sig.param_is_string,
            &BTreeMap::new(),
            &scope,
        )?;
        self.monad_mode = prev_mode;

        if is_entry && head == "main" && pvars.is_empty() {
            self.entry_target = Some(sym.clone());
        }
        self.shared
            .borrow_mut()
            .funcs
            .push(simple_fn(sym, is_pub, pvars, body));
        Ok(())
    }

    fn lower_clause_list(
        &mut self,
        clauses: &[&CstNode],
        pvars: &[String],
        param_is_float: &[bool],
        param_is_string: &[bool],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut parsed: Vec<(Vec<Pat>, &CstNode, Option<&CstNode>)> =
            Vec::with_capacity(clauses.len());
        for fb in clauses {
            let fba = fb.child_rule("FunBindAt").unwrap();
            let lhs = fba.child_rule("LhsExpr").unwrap();
            let rhs = fba.child_rule("FunRhs").unwrap();
            let wc = fba.child_rule("WhereClause");
            let (_, pats) = self.extract_lhs_pats(lhs)?;
            parsed.push((pats, rhs, wc));
        }

        // Unpack String-typed params once if annotated as `String` in signature.
        let mut unpack_prefix: Vec<(String, String)> = Vec::new();
        let mut effective_pvars = pvars.to_vec();
        let mut s_cur = scope.clone();
        for (idx, pv) in pvars.iter().enumerate() {
            if param_is_string.get(idx).copied().unwrap_or(false) {
                let upv = self.fresh_name("_chs");
                unpack_prefix.push((upv.clone(), pv.clone()));
                effective_pvars[idx] = upv.clone();
                s_cur.insert(upv);
            }
        }

        // Wrap list-matched pvars with `_rt_force_list` (or `_n` for nested list patterns).
        let mut force_prefix: Vec<(String, String, usize)> = Vec::new();
        for (arg_idx, epv) in effective_pvars.iter_mut().enumerate() {
            let depth = parsed
                .iter()
                .filter_map(|(ps, _, _)| ps.get(arg_idx).map(pat_list_depth))
                .max()
                .unwrap_or(0);
            if depth > 0 {
                let fv = self.fresh_name("_fl");
                force_prefix.push((fv.clone(), epv.clone(), depth));
                *epv = fv;
                s_cur.insert(epv.clone());
            }
        }

        let core_body = if parsed.len() == 1
            && parsed[0]
                .0
                .iter()
                .all(|p| matches!(p, Pat::Var(_) | Pat::Wild))
        {
            let mut env2 = outer_env.clone();
            for (idx, (pat, pv)) in parsed[0].0.iter().zip(effective_pvars.iter()).enumerate() {
                if let Pat::Var(raw) = pat {
                    env2.insert(
                        raw.clone(),
                        Binding::Val {
                            var: pv.clone(),
                            is_float: param_is_float.get(idx).copied().unwrap_or(false),
                            is_str: param_is_string.get(idx).copied().unwrap_or(false),
                        },
                    );
                }
            }
            self.lower_fun_rhs(parsed[0].1, parsed[0].2, &env2, &s_cur)?
        } else if effective_pvars.is_empty() {
            self.lower_fun_rhs(parsed[0].1, parsed[0].2, outer_env, &s_cur)?
        } else {
            let (scrut_expr, sv, s2) = if effective_pvars.len() == 1 {
                (
                    var(&effective_pvars[0]),
                    effective_pvars[0].clone(),
                    s_cur.clone(),
                )
            } else {
                let tv = self.fresh_name("_args");
                let mut s = s_cur.clone();
                s.insert(tv.clone());
                let tuple_e = self.build_tuple_expr(effective_pvars.iter().map(var).collect());
                (tuple_e, tv, s)
            };

            let mut arms: Vec<PatArm<'static>> = Vec::with_capacity(parsed.len());
            for (pats, rhs, wc) in parsed {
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
                let wc_c = wc.cloned();
                let oe = outer_env.clone();
                let ctx_clone = self.clone();

                arms.push((
                    combined_pat,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        let mut sub = ctx_clone;
                        sub.shared.borrow_mut().fresh = fr.clone();
                        let mut env2 = oe;
                        for (k, v) in p_env {
                            env2.insert(
                                k.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float: float_vars.contains(k),
                                    is_str: false,
                                },
                            );
                        }
                        let e = sub
                            .lower_fun_rhs(&rhs_c, wc_c.as_ref(), &env2, p_scope)
                            .unwrap_or_else(|_| unit());
                        *fr = sub.shared.borrow().fresh.clone();
                        e
                    }),
                ));
            }

            let empty = BTreeMap::new();
            let mut fr = self.shared.borrow().fresh.clone();
            let compiled = compile_pat_arms(&sv, arms, &empty, &s2, &mut fr);
            self.shared.borrow_mut().fresh = fr;
            if effective_pvars.len() == 1 {
                compiled
            } else {
                let_in(sv, scrut_expr, compiled)
            }
        };

        let mut res = core_body;
        for (fv, src, depth) in force_prefix.into_iter().rev() {
            let forced_e = if depth <= 1 {
                let ffn = self.ensure_rt_force_list();
                app(ffn, vec![var(&src)])
            } else {
                let ffn = self.ensure_rt_force_list_n();
                app(ffn, vec![var(&src), int(depth as i64)])
            };
            res = let_in(fv, forced_e, res);
        }
        for (upv, src) in unpack_prefix.into_iter().rev() {
            let ufn = self.ensure_rt_unpack();
            res = let_in(upv, app(ufn, vec![var(&src), int(0)]), res);
        }
        Ok(res)
    }

    fn lower_fun_rhs(
        &mut self,
        rhs: &CstNode,
        wc: Option<&CstNode>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut env_after = env.clone();
        if let Some(w) = wc
            && let Some(blk) = w.child_rule("BlockAfter")
        {
            env_after = self.lower_where_block(blk, &env_after, scope)?;
        }
        if let Some(e) = rhs.child_rule("Expr") {
            return Ok(self.lower_expr(e, &env_after, scope)?.expr);
        }
        let guards = rhs.child_rules("GuardedRhs");
        let mut acc = int(0);
        for g in guards.into_iter().rev() {
            let es = g.child_rules("Expr");
            if es.len() < 2 {
                continue;
            }
            let cond_node = es[0];
            let body_node = es[1];
            let body_e = self.lower_expr(body_node, &env_after, scope)?.expr;
            if cond_node.collect_text().trim() == "otherwise" {
                acc = body_e;
            } else {
                let cond_e = self.lower_expr(cond_node, &env_after, scope)?.expr;
                acc = if_else(cond_e, body_e, acc);
            }
        }
        Ok(acc)
    }

    fn lower_where_block(
        &mut self,
        blk: &CstNode,
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Binding>, String> {
        let mut env_after = outer_env.clone();
        let tds = blk.child_rules("TopDecl");
        self.lower_local_decl_slice(&tds, &mut env_after, scope)?;
        Ok(env_after)
    }

    fn lower_local_decl_slice(
        &mut self,
        decls: &[&CstNode],
        env_after: &mut BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<(), String> {
        let mut local_sigs: BTreeMap<String, FnSig> = BTreeMap::new();
        for d in decls {
            if let Some(ts) = d.child_rule("TypeSig") {
                let sig = parse_fn_sig(ts.child_rule("TypeExpr"));
                for vn in ts.child_rules("VarName") {
                    local_sigs.insert(clean_hs_name(vn), sig.clone());
                }
            }
        }

        struct LocalGroup<'a> {
            head: String,
            sig: FnSig,
            sym: String,
            pvars: Vec<String>,
            inner_scope: BTreeSet<String>,
            clauses: Vec<&'a CstNode>,
            caps: Vec<String>,
        }

        let mut groups: Vec<LocalGroup<'_>> = Vec::new();
        let mut i = 0;
        while i < decls.len() {
            if let Some(fb) = decls[i].child_rule("FunBind")
                && let Some((head, arity)) = funbind_head_and_arity(fb)
            {
                let mut clauses = vec![fb];
                i += 1;
                while i < decls.len() {
                    if let Some(fb2) = decls[i].child_rule("FunBind")
                        && funbind_head_and_arity(fb2).is_some_and(|(h2, _)| h2 == head)
                    {
                        clauses.push(fb2);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let sig = local_sigs.get(&head).cloned().unwrap_or_default();
                let sym = self.fresh_name(&format!("{}__{}", self.mod_name, clean_hs_sym(&head)));
                let pvars: Vec<String> = (0..arity)
                    .map(|k| self.fresh_name(&format!("_{}_a{k}", clean_hs_sym(&head))))
                    .collect();
                let mut inner_scope = scope.clone();
                for pv in &pvars {
                    inner_scope.insert(pv.clone());
                }
                env_after.insert(
                    head.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: Vec::new(),
                        arity,
                        ret_float: sig.ret_is_float,
                    },
                );
                groups.push(LocalGroup {
                    head,
                    sig,
                    sym,
                    pvars,
                    inner_scope,
                    clauses,
                    caps: Vec::new(),
                });
                continue;
            }
            i += 1;
        }

        if groups.is_empty() {
            return Ok(());
        }

        let mut bodies: Vec<FrontendExpr> = Vec::with_capacity(groups.len());
        for _pass in 0..=groups.len() {
            bodies.clear();
            let mut changed = false;
            for g in &mut groups {
                let body = self.lower_clause_list(
                    &g.clauses,
                    &g.pvars,
                    &g.sig.param_is_float,
                    &g.sig.param_is_string,
                    env_after,
                    &g.inner_scope,
                )?;
                let bound: BTreeSet<String> = g.pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &bound, &mut fvs);
                let new_caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
                if new_caps != g.caps {
                    g.caps = new_caps;
                    env_after.insert(
                        g.head.clone(),
                        Binding::LocalFn {
                            sym: g.sym.clone(),
                            caps: g.caps.clone(),
                            arity: g.pvars.len(),
                            ret_float: g.sig.ret_is_float,
                        },
                    );
                    changed = true;
                }
                bodies.push(body);
            }
            if !changed {
                break;
            }
        }

        for (g, body) in groups.into_iter().zip(bodies) {
            let mut full_params = g.caps;
            full_params.extend(g.pvars);
            self.shared
                .borrow_mut()
                .funcs
                .push(simple_fn(g.sym, false, full_params, body));
        }
        Ok(())
    }

    fn lower_expr(
        &mut self,
        e: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(oe) = e.child_rule("OpExpr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let mut t = self.lower_op_expr(oe, env, scope)?;
        if let Some(te) = e.child_rule("TypeExpr") {
            let txt = te.collect_text();
            if txt.contains("Double") {
                t.is_float = true;
            }
            if txt.trim() == "String" {
                t.is_str = true;
            }
        }
        Ok(t)
    }

    fn lower_op_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let nts = oe.child_rules("NegTerm");
        if nts.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        let mut atoms = Vec::with_capacity(nts.len());
        for nt in &nts {
            atoms.push(self.lower_neg_term(nt, env, scope)?);
        }
        let mut ops = Vec::new();
        for ch in &oe.children {
            if (ch.is_token && ch.text == "$") || (!ch.is_token && ch.kind == "Sym") {
                ops.push(ch.collect_text().trim().to_owned());
            } else if !ch.is_token && ch.kind == "InfixOp" {
                let mut txt = ch.collect_text().trim().to_owned();
                if let Some(inner) = txt.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
                    txt = inner.to_owned();
                }
                ops.push(self.resolve_qual(&txt));
            }
        }
        if ops.is_empty() {
            return Ok(atoms.into_iter().next().unwrap());
        }
        let first = atoms.remove(0);
        let pairs: Vec<(String, TypedExpr)> = ops.into_iter().zip(atoms).collect();
        let mut pos = 0;
        Ok(fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| match op {
                "$" => (1, true),
                ">>=" | ">>" => (2, false),
                "||" => (3, true),
                "&&" => (4, true),
                "==" | "/=" | "<" | "<=" | ">" | ">=" | "<*>" | ".|." | "xor" => (5, false),
                ":" | "++" => (6, true),
                "+" | "-" | ".&." => (7, false),
                "*" | "/" | "mod" | "div" | "quot" | "rem" => (8, false),
                "." | "!!" => (9, false),
                _ => (5, false),
            },
            &mut |l, op, r| self.combine_hs_op(l, op, r, env),
        ))
    }

    fn combine_hs_op(
        &mut self,
        l: TypedExpr,
        op: &str,
        r: TypedExpr,
        env: &BTreeMap<String, Binding>,
    ) -> TypedExpr {
        if let Some(b) = env.get(op).cloned() {
            return self.call_binding(b, vec![l, r]);
        }
        if let Some((sym, arity, _)) = self.mod_fns.get(op).cloned() {
            let sig = self.fn_sigs.get(op);
            let ret_f = sig.is_some_and(|s| s.ret_is_float);
            let ret_st = sig.is_some_and(|s| s.ret_is_state);
            return self.call_mod_fn(&sym, arity, ret_f, ret_st, vec![l, r]);
        }
        let orig = op.to_owned();
        let base = self.builtin_name(op);
        let op = base.as_str();
        match op {
            "$" => TypedExpr::scalar(call_closure(l.expr, vec![r.expr])),
            "." => {
                let av = self.fresh_name("_comp");
                let body = call_closure(l.expr, vec![call_closure(r.expr, vec![var(&av)])]);
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::from([av.clone()]), &mut fvs);
                let caps: Vec<String> = fvs.into_iter().collect();
                TypedExpr::scalar(self.lift_closure_with_caps(vec![av], body, caps))
            }
            ">>" => {
                if l.is_state || r.is_state || self.monad_mode == MonadMode::State {
                    let st_v = self.fresh_name("_st_seq");
                    let pv = self.fresh_name("_sp");
                    let uv = self.fresh_name("_su");
                    let st2 = self.fresh_name("_st2");
                    let body = let_in(
                        &pv,
                        call_closure(l.expr, vec![var(&st_v)]),
                        case_expr(
                            var(&pv),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE2,
                                ctor_name: "_Tuple2".to_owned(),
                                bindings: vec![uv, st2.clone()],
                                body: call_closure(r.expr, vec![var(&st2)]),
                            }],
                            None,
                        ),
                    );
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&body, &BTreeSet::from([st_v.clone()]), &mut fvs);
                    let caps: Vec<String> = fvs.into_iter().collect();
                    return TypedExpr::state_val(self.lift_closure_with_caps(
                        vec![st_v],
                        body,
                        caps,
                    ));
                }
                let seq_v = self.fresh_name("_seq");
                TypedExpr {
                    expr: let_in(seq_v, l.expr, r.expr),
                    is_float: r.is_float,
                    is_str: r.is_str,
                    is_state: false,
                }
            }
            ">>=" => {
                if l.is_state || self.monad_mode == MonadMode::State {
                    let st_v = self.fresh_name("_st_b");
                    let pv = self.fresh_name("_sp");
                    let av = self.fresh_name("_sa");
                    let st2 = self.fresh_name("_st2");
                    let body = let_in(
                        &pv,
                        call_closure(l.expr, vec![var(&st_v)]),
                        case_expr(
                            var(&pv),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE2,
                                ctor_name: "_Tuple2".to_owned(),
                                bindings: vec![av.clone(), st2.clone()],
                                body: call_closure(
                                    call_closure(r.expr, vec![var(&av)]),
                                    vec![var(&st2)],
                                ),
                            }],
                            None,
                        ),
                    );
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&body, &BTreeSet::from([st_v.clone()]), &mut fvs);
                    let caps: Vec<String> = fvs.into_iter().collect();
                    return TypedExpr::state_val(self.lift_closure_with_caps(
                        vec![st_v],
                        body,
                        caps,
                    ));
                }
                TypedExpr::scalar(call_closure(r.expr, vec![l.expr]))
            }
            "!!" => {
                let ifn = self.ensure_rt_list_index();
                TypedExpr::scalar(app(ifn, vec![l.expr, r.expr]))
            }
            ":" => {
                let mut fvs = BTreeSet::new();
                collect_free_vars(&r.expr, &BTreeSet::new(), &mut fvs);
                let caps: Vec<String> = fvs.into_iter().collect();
                let thunk = self.lift_closure_with_caps(vec!["_thk_u".to_owned()], r.expr, caps);
                TypedExpr::scalar(make_con(TAG_LCONS, "_LCons", vec![l.expr, thunk]))
            }
            "++" => {
                if l.is_str || r.is_str {
                    TypedExpr::text(prim(PrimOp::Append, vec![l.expr, r.expr]))
                } else {
                    let afn = self.ensure_rt_list_append();
                    TypedExpr::scalar(app(afn, vec![l.expr, r.expr]))
                }
            }
            "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
            "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
            "+" | "-" | "*" | "/" => {
                let is_f = l.is_float || r.is_float;
                let le = hs_promote_lit(l.expr, l.is_float, is_f);
                let re = hs_promote_lit(r.expr, r.is_float, is_f);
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
                    is_state: false,
                }
            }
            "mod" | "rem" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
            "div" | "quot" => TypedExpr::scalar(prim(PrimOp::Div, vec![l.expr, r.expr])),
            ".&." => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![l.expr, r.expr])),
            ".|." => TypedExpr::scalar(prim(PrimOp::BitOr, vec![l.expr, r.expr])),
            "xor" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![l.expr, r.expr])),
            "shiftL" => TypedExpr::scalar(prim(PrimOp::Shl, vec![l.expr, r.expr])),
            "shiftR" => TypedExpr::scalar(prim(PrimOp::AShr, vec![l.expr, r.expr])),
            "==" | "/=" | "<" | "<=" | ">" | ">=" => {
                let is_f = l.is_float || r.is_float;
                let le = hs_promote_lit(l.expr, l.is_float, is_f);
                let re = hs_promote_lit(r.expr, r.is_float, is_f);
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
            _ => match self.imported_sym(&orig) {
                Some(sym) => TypedExpr::scalar(app(sym, vec![l.expr, r.expr])),
                None => self.unresolved(&orig),
            },
        }
    }

    fn lower_neg_term(
        &mut self,
        nt: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ae = nt.child_rule("AppExpr").unwrap();
        let inner = self.lower_app_expr(ae, env, scope)?;
        let is_neg = nt.has_token("-") || nt.child_rule("Sym").is_some();
        if !is_neg {
            return Ok(inner);
        }
        Ok(if inner.is_float {
            TypedExpr::float(prim(PrimOp::FNeg, vec![inner.expr]))
        } else {
            TypedExpr::scalar(prim(PrimOp::Neg, vec![inner.expr]))
        })
    }

    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(c) = ae.child_rule("CaseExpr") {
            return self.lower_case_expr(c, env, scope);
        }
        if let Some(d) = ae.child_rule("DoExpr") {
            return self.lower_do_expr(d, env, scope);
        }
        if let Some(l) = ae.child_rule("LetExpr") {
            return self.lower_let_expr(l, env, scope);
        }
        if let Some(i) = ae.child_rule("IfExpr") {
            return self.lower_if_expr(i, env, scope);
        }
        if let Some(lam) = ae.child_rule("LamExpr") {
            return self.lower_lam_expr(lam, env, scope);
        }

        let ses = ae.child_rules("SimpleExpr");
        if ses.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        if ses.len() == 1 {
            return self.lower_simple_expr(ses[0], env, scope);
        }
        let head_name = ses[0].child_rule("QName").map(|q| self.qname(q));
        let mut args = Vec::with_capacity(ses.len() - 1);
        for s in &ses[1..] {
            args.push(self.lower_simple_expr(s, env, scope)?);
        }
        if let Some(raw) = head_name {
            return Ok(self.lower_hs_call(&raw, args, env, scope));
        }
        let callee = self.lower_simple_expr(ses[0], env, scope)?;
        Ok(TypedExpr::scalar(call_closure(
            callee.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    fn lower_hs_call(
        &mut self,
        raw: &str,
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> TypedExpr {
        if let Some(b) = env.get(raw).cloned() {
            return self.call_binding(b, args);
        }
        if let Some((sym, arity, _)) = self.mod_fns.get(raw).cloned() {
            let sig = self.fn_sigs.get(raw);
            let ret_f = sig.is_some_and(|s| s.ret_is_float);
            let ret_st = sig.is_some_and(|s| s.ret_is_state);
            return self.call_mod_fn(&sym, arity, ret_f, ret_st, args);
        }
        if let Some((cname, tag, _)) = self.lookup_ctor(raw) {
            return TypedExpr::scalar(make_con(
                tag,
                cname,
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }
        let orig = raw.to_owned();
        let base = self.builtin_name(raw);
        let raw = base.as_str();
        if let Some(msg) = unsupported_builtin_arg(raw, &args) {
            return self.compile_error(msg);
        }
        match raw {
            "print" if !args.is_empty() => {
                let s = prim(
                    PrimOp::IntToStr,
                    vec![args.into_iter().next().unwrap().expr],
                );
                let mut fr = self.shared.borrow().fresh.clone();
                let res = rt_println(s, &mut fr);
                self.shared.borrow_mut().fresh = fr;
                return TypedExpr::scalar(res);
            }
            "putStrLn" if !args.is_empty() => {
                let mut fr = self.shared.borrow().fresh.clone();
                let res = rt_println(args.into_iter().next().unwrap().expr, &mut fr);
                self.shared.borrow_mut().fresh = fr;
                return TypedExpr::scalar(res);
            }
            "show" if !args.is_empty() => {
                return TypedExpr::text(prim(
                    PrimOp::IntToStr,
                    vec![args.into_iter().next().unwrap().expr],
                ));
            }
            "round" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap().expr;
                let v = self.fresh_name("_rnd");
                return TypedExpr::scalar(let_in(
                    &v,
                    a,
                    if_else(
                        prim(PrimOp::FGe, vec![var(&v), float_lit(0.0)]),
                        prim(
                            PrimOp::FloatToInt,
                            vec![prim(PrimOp::FAdd, vec![var(&v), float_lit(0.5)])],
                        ),
                        prim(
                            PrimOp::FloatToInt,
                            vec![prim(PrimOp::FSub, vec![var(&v), float_lit(0.5)])],
                        ),
                    ),
                ));
            }
            "abs" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap();
                let v = self.fresh_name("_abs");
                if a.is_float {
                    return TypedExpr::float(let_in(
                        &v,
                        a.expr,
                        if_else(
                            prim(PrimOp::FLt, vec![var(&v), float_lit(0.0)]),
                            prim(PrimOp::FNeg, vec![var(&v)]),
                            var(&v),
                        ),
                    ));
                }
                return TypedExpr::scalar(let_in(
                    &v,
                    a.expr,
                    if_else(
                        prim(PrimOp::Lt, vec![var(&v), int(0)]),
                        prim(PrimOp::Neg, vec![var(&v)]),
                        var(&v),
                    ),
                ));
            }
            "not" if !args.is_empty() => {
                return TypedExpr::scalar(if_else(
                    args.into_iter().next().unwrap().expr,
                    bool_lit(false),
                    bool_lit(true),
                ));
            }
            "ord" | "chr" if !args.is_empty() => {
                return args.into_iter().next().unwrap();
            }
            "isDigit" if !args.is_empty() => {
                let c = args.into_iter().next().unwrap().expr;
                let v = self.fresh_name("_dg");
                return TypedExpr::scalar(let_in(
                    &v,
                    c,
                    if_else(
                        prim(PrimOp::Ge, vec![var(&v), int(48)]),
                        prim(PrimOp::Le, vec![var(&v), int(57)]),
                        bool_lit(false),
                    ),
                ));
            }
            "newIORef" if !args.is_empty() => {
                return TypedExpr::scalar(prim(
                    PrimOp::RefNew,
                    vec![args.into_iter().next().unwrap().expr],
                ));
            }
            "readIORef" if !args.is_empty() => {
                return TypedExpr::scalar(prim(
                    PrimOp::RefGet,
                    vec![args.into_iter().next().unwrap().expr],
                ));
            }
            "writeIORef" if args.len() >= 2 => {
                return TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "modifyIORef'" | "modifyIORef" if args.len() >= 2 => {
                let rv = args[0].expr.clone();
                let new_v = call_closure(
                    args[1].expr.clone(),
                    vec![prim(PrimOp::RefGet, vec![rv.clone()])],
                );
                return TypedExpr::scalar(prim(PrimOp::RefSet, vec![rv, new_v]));
            }
            "throwIO" if !args.is_empty() => {
                return TypedExpr::scalar(throw_expr(args.into_iter().next().unwrap().expr));
            }
            "catch" if args.len() >= 2 => {
                let act = args[0].expr.clone();
                let h = args[1].expr.clone();
                let cv = self.fresh_name("_ex");
                return TypedExpr::scalar(try_catch(act, &cv, call_closure(h, vec![var(&cv)])));
            }
            "return" | "pure" if !args.is_empty() => {
                let val = args.into_iter().next().unwrap();
                if self.monad_mode == MonadMode::State {
                    let st_v = self.fresh_name("_st_ret");
                    let body = make_con(TAG_TUPLE2, "_Tuple2", vec![val.expr, var(&st_v)]);
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&body, &BTreeSet::from([st_v.clone()]), &mut fvs);
                    let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
                    return TypedExpr::state_val(self.lift_closure_with_caps(
                        vec![st_v],
                        body,
                        caps,
                    ));
                }
                return val;
            }
            "put" if !args.is_empty() => {
                let new_s = args.into_iter().next().unwrap().expr;
                let st_v = self.fresh_name("_st_put");
                let body = make_con(TAG_TUPLE2, "_Tuple2", vec![unit(), new_s]);
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::from([st_v.clone()]), &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
                return TypedExpr::state_val(self.lift_closure_with_caps(vec![st_v], body, caps));
            }
            "modify" | "modify'" if !args.is_empty() => {
                let fn_e = args.into_iter().next().unwrap().expr;
                let st_v = self.fresh_name("_st_mod");
                let new_s = call_closure(fn_e, vec![var(&st_v)]);
                let body = make_con(TAG_TUPLE2, "_Tuple2", vec![unit(), new_s]);
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::from([st_v.clone()]), &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
                return TypedExpr::state_val(self.lift_closure_with_caps(vec![st_v], body, caps));
            }
            "runState" if args.len() >= 2 => {
                return TypedExpr::scalar(call_closure(
                    args[0].expr.clone(),
                    vec![args[1].expr.clone()],
                ));
            }
            "execState" if args.len() >= 2 => {
                let pv = self.fresh_name("_es");
                let vv = self.fresh_name("_esv");
                let sv = self.fresh_name("_ess");
                let call = call_closure(args[0].expr.clone(), vec![args[1].expr.clone()]);
                return TypedExpr::scalar(let_in(
                    &pv,
                    call,
                    case_expr(
                        var(&pv),
                        vec![FrontendAlt {
                            tag: TAG_TUPLE2,
                            ctor_name: "_Tuple2".to_owned(),
                            bindings: vec![vv, sv.clone()],
                            body: var(&sv),
                        }],
                        None,
                    ),
                ));
            }
            "evalState" if args.len() >= 2 => {
                let pv = self.fresh_name("_evs");
                let vv = self.fresh_name("_evv");
                let sv = self.fresh_name("_evst");
                let call = call_closure(args[0].expr.clone(), vec![args[1].expr.clone()]);
                return TypedExpr::scalar(let_in(
                    &pv,
                    call,
                    case_expr(
                        var(&pv),
                        vec![FrontendAlt {
                            tag: TAG_TUPLE2,
                            ctor_name: "_Tuple2".to_owned(),
                            bindings: vec![vv.clone(), sv],
                            body: var(&vv),
                        }],
                        None,
                    ),
                ));
            }
            "fst" if !args.is_empty() => {
                let av = self.fresh_name("_fa");
                let bv = self.fresh_name("_fb");
                return TypedExpr::scalar(case_expr(
                    args.into_iter().next().unwrap().expr,
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![av.clone(), bv],
                        body: var(&av),
                    }],
                    None,
                ));
            }
            "snd" if !args.is_empty() => {
                let av = self.fresh_name("_sa");
                let bv = self.fresh_name("_sb");
                return TypedExpr::scalar(case_expr(
                    args.into_iter().next().unwrap().expr,
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![av, bv.clone()],
                        body: var(&bv),
                    }],
                    None,
                ));
            }
            "zipWith" if args.len() >= 3 => {
                let zfn = self.ensure_rt_zip_with();
                return TypedExpr::scalar(app(
                    zfn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "drop" if args.len() >= 2 => {
                let dfn = self.ensure_rt_drop();
                return TypedExpr::scalar(app(
                    dfn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "tail" if !args.is_empty() => {
                let tfn = self.ensure_rt_tail();
                return TypedExpr::scalar(app(tfn, vec![args.into_iter().next().unwrap().expr]));
            }
            "head" if !args.is_empty() => {
                let hfn = self.ensure_rt_head();
                return TypedExpr::scalar(app(hfn, vec![args.into_iter().next().unwrap().expr]));
            }
            "null" if !args.is_empty() => {
                let nfn = self.ensure_rt_null();
                return TypedExpr::scalar(app(nfn, vec![args.into_iter().next().unwrap().expr]));
            }
            "map" if args.len() >= 2 => {
                let mfn = self.ensure_rt_map();
                return TypedExpr::scalar(app(
                    mfn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "filter" if args.len() >= 2 => {
                let ffn = self.ensure_rt_filter();
                return TypedExpr::scalar(app(
                    ffn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "foldr" if args.len() >= 3 => {
                let ffn = self.ensure_rt_foldr();
                return TypedExpr::scalar(app(
                    ffn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "reverse" if !args.is_empty() => {
                let rfn = self.ensure_rt_reverse();
                return TypedExpr::scalar(app(rfn, vec![args.into_iter().next().unwrap().expr]));
            }
            "repeat" if !args.is_empty() => {
                let rfn = self.ensure_rt_repeat();
                return TypedExpr::scalar(app(rfn, vec![args.into_iter().next().unwrap().expr]));
            }
            "iterate" if args.len() >= 2 => {
                let ifn = self.ensure_rt_iterate();
                return TypedExpr::scalar(app(
                    ifn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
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
            "even" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap().expr;
                return TypedExpr::scalar(prim(
                    PrimOp::Eq,
                    vec![prim(PrimOp::Mod, vec![a, int(2)]), int(0)],
                ));
            }
            "odd" if !args.is_empty() => {
                let a = args.into_iter().next().unwrap().expr;
                return TypedExpr::scalar(prim(
                    PrimOp::Ne,
                    vec![prim(PrimOp::Mod, vec![a, int(2)]), int(0)],
                ));
            }
            "id" if !args.is_empty() => {
                return args.into_iter().next().unwrap();
            }
            "const" if args.len() >= 2 => {
                return args.into_iter().next().unwrap();
            }
            "shiftL" | "shiftR" | "xor" | ".&." | ".|." | "quot" | "rem" | "div" | "mod" | "+"
            | "-" | "*" | "/" | "==" | "/=" | "<" | "<=" | ">" | ">=" | "!!" | "++"
                if args.len() >= 2 =>
            {
                return self.combine_hs_op(args[0].clone(), raw, args[1].clone(), env);
            }
            "mapM" if args.len() >= 2 => {
                let f_arg = args[0].expr.clone();
                let xs_arg = args[1].expr.clone();
                let mfn = self.ensure_rt_map_m_state();
                let st_v = self.fresh_name("_mst");
                let body = app(
                    mfn,
                    vec![
                        f_arg,
                        xs_arg,
                        var(&st_v),
                        make_con(TAG_NIL, "Nil", Vec::new()),
                    ],
                );
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::from([st_v.clone()]), &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
                return TypedExpr::scalar(self.lift_closure_with_caps(vec![st_v], body, caps));
            }
            "take" if args.len() >= 2 => {
                let tfn = self.ensure_rt_take();
                return TypedExpr::scalar(app(
                    tfn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "length" if !args.is_empty() => {
                let lfn = self.ensure_rt_length();
                return TypedExpr::scalar(app(lfn, vec![args[0].expr.clone()]));
            }
            "sum" if !args.is_empty() => {
                let sfn = self.ensure_rt_sum();
                return TypedExpr::scalar(app(sfn, vec![args[0].expr.clone()]));
            }
            "foldl'" | "foldl" if args.len() >= 3 => {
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
            "zip" if args.len() >= 2 => {
                let zfn = self.ensure_rt_zip();
                return TypedExpr::scalar(app(
                    zfn,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ));
            }
            "M.insert" | "insert" if args.len() >= 3 => {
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
            "M.findWithDefault" | "findWithDefault" if args.len() >= 3 => {
                let ffn = self.ensure_rt_sm_find_default();
                return TypedExpr::scalar(app(
                    ffn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            "S.fromList" | "fromList" if !args.is_empty() => {
                let sfn = self.ensure_rt_set_from_list();
                return TypedExpr::scalar(app(
                    sfn,
                    vec![
                        args[0].expr.clone(),
                        make_con(TAG_NOTHING, "Nothing", Vec::new()),
                    ],
                ));
            }
            "S.foldl'" if args.len() >= 3 => {
                let sfn = self.ensure_rt_set_foldl();
                return TypedExpr::scalar(app(
                    sfn,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ));
            }
            _ => {}
        }

        if is_ctor_name(raw) {
            let tag = self.register_ctor(raw, args.len());
            return TypedExpr::scalar(make_con(
                tag,
                raw,
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }

        match self.imported_sym(&orig) {
            Some(sym) => TypedExpr::scalar(app(sym, args.into_iter().map(|a| a.expr).collect())),
            None => self.unresolved(&orig),
        }
    }

    /// The symbol of a name that an `import` of a user module brings into scope.
    fn imported_sym(&self, raw: &str) -> Option<String> {
        self.shared
            .borrow()
            .imports
            .resolve(raw)
            .as_deref()
            .map(clean_hs_sym)
    }

    /// Record `unknown function` (ADR 0049 I2) and return a placeholder; `compile_source` fails.
    fn unresolved(&self, raw: &str) -> TypedExpr {
        self.compile_error(format!("unknown function '{raw}'"))
    }

    fn compile_error(&self, msg: String) -> TypedExpr {
        let mut st = self.shared.borrow_mut();
        if !st.errors.contains(&msg) {
            st.errors.push(msg);
        }
        TypedExpr::scalar(unit())
    }

    fn call_binding(&mut self, b: Binding, args: Vec<TypedExpr>) -> TypedExpr {
        match b {
            Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float,
            } => {
                let mut full: Vec<FrontendExpr> = caps.iter().map(var).collect();
                let a_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                if a_exprs.len() < arity {
                    let rem = arity - a_exprs.len();
                    return TypedExpr::scalar(self.partial_app(&sym, a_exprs, caps, rem));
                }
                let direct: Vec<FrontendExpr> = a_exprs[..arity].to_vec();
                full.extend(direct);
                let res = app(sym, full);
                if a_exprs.len() > arity {
                    return TypedExpr::scalar(call_closure(res, a_exprs[arity..].to_vec()));
                }
                TypedExpr {
                    expr: res,
                    is_float: ret_float,
                    is_str: false,
                    is_state: false,
                }
            }
            Binding::Val { var: v, .. } => TypedExpr::scalar(call_closure(
                var(v),
                args.into_iter().map(|a| a.expr).collect(),
            )),
        }
    }

    fn call_mod_fn(
        &mut self,
        sym: &str,
        arity: usize,
        ret_f: bool,
        ret_st: bool,
        args: Vec<TypedExpr>,
    ) -> TypedExpr {
        let a_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
        if a_exprs.len() < arity {
            let rem = arity - a_exprs.len();
            return TypedExpr::scalar(self.partial_app(sym, a_exprs, Vec::new(), rem));
        }
        let direct = a_exprs[..arity].to_vec();
        let res = app(sym, direct);
        if a_exprs.len() > arity {
            return TypedExpr::scalar(call_closure(res, a_exprs[arity..].to_vec()));
        }
        TypedExpr {
            expr: res,
            is_float: ret_f,
            is_str: false,
            is_state: ret_st,
        }
    }

    /// A simple expression with its record braces: `C {f = e}` builds `C` with the fields
    /// in declaration order, and `e {f = e'}` rebuilds the value of `e` with `f` replaced
    /// (ADR 0048).
    fn lower_simple_expr(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let recs = se.child_rules("RecordBraces");
        if recs.is_empty() {
            return self.lower_simple_atom(se, env, scope);
        }
        let con = se
            .child_rule("QName")
            .map(|q| self.qname(q))
            .filter(|n| n.starts_with(|c: char| c.is_ascii_uppercase()));
        let (base, updates) = match con {
            Some(c) => (self.lower_record_con(&c, recs[0], env, scope)?, &recs[1..]),
            None => (self.lower_simple_atom(se, env, scope)?, &recs[..]),
        };
        updates.iter().try_fold(base, |acc, rb| {
            self.lower_record_update(acc, rb, env, scope)
        })
    }

    fn field_binds<'n>(&self, rb: &'n CstNode) -> Vec<(String, &'n CstNode)> {
        rb.child_rules("FieldBind")
            .into_iter()
            .filter_map(|fb| {
                let name = self.field_name(fb.child_rule("QVarId")?.collect_text().trim());
                Some((name, fb.child_rule("Expr")?))
            })
            .collect()
    }

    /// The constructor `c` and its field names. A constructor declared without record
    /// syntax has unnamed fields, so only `C {}` can use it.
    fn record_ctor(&self, c: &str) -> Result<(String, u32, Vec<String>), String> {
        let (cname, tag, arity) = self
            .lookup_ctor(c)
            .ok_or_else(|| format!("unknown record constructor '{c}'"))?;
        let fields = self.shared.borrow().ctor_fields.get(c).cloned();
        Ok((
            cname,
            tag,
            fields.unwrap_or_else(|| vec![String::new(); arity]),
        ))
    }

    fn lower_record_con(
        &mut self,
        c: &str,
        rb: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let (cname, tag, fields) = self.record_ctor(c)?;
        let binds = self.field_binds(rb);
        if let Some((n, _)) = binds.iter().find(|(n, _)| !fields.contains(n)) {
            return Err(format!("constructor '{c}' has no field '{n}'"));
        }
        let args = fields
            .iter()
            .map(|f| match binds.iter().find(|(n, _)| n == f) {
                Some((_, e)) => self.lower_expr(e, env, scope).map(|t| t.expr),
                None => Ok(hs_error(&format!(
                    "missing field '{f}' in record construction '{c}'"
                ))),
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(TypedExpr::scalar(make_con(tag, cname, args)))
    }

    fn lower_record_update(
        &mut self,
        base: TypedExpr,
        rb: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let binds = self.field_binds(rb);
        let vals = binds
            .iter()
            .map(|(n, e)| {
                let v = self.fresh_name("_ru");
                self.lower_expr(e, env, scope)
                    .map(|t| (n.clone(), v, t.expr))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let candidates: Vec<(String, Vec<String>)> = self
            .shared
            .borrow()
            .ctor_fields
            .iter()
            .filter(|(_, fs)| vals.iter().all(|(n, _, _)| fs.contains(n)))
            .map(|(c, fs)| (c.clone(), fs.clone()))
            .collect();
        if candidates.is_empty() {
            let names: Vec<&str> = vals.iter().map(|(n, _, _)| n.as_str()).collect();
            return Err(format!("no constructor has the fields {names:?}"));
        }
        let alts = candidates
            .iter()
            .map(|(c, fs)| {
                let (cname, tag, _) = self.record_ctor(c)?;
                let binders: Vec<String> = fs.iter().map(|_| self.fresh_name("_rf")).collect();
                let fields = fs
                    .iter()
                    .zip(&binders)
                    .map(|(f, b)| {
                        vals.iter()
                            .find(|(n, _, _)| n == f)
                            .map_or_else(|| var(b), |(_, v, _)| var(v))
                    })
                    .collect();
                Ok(FrontendAlt {
                    tag,
                    ctor_name: cname.clone(),
                    bindings: binders,
                    body: make_con(tag, cname, fields),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let sv = self.fresh_name("_rub");
        let rebuilt = let_in(
            &sv,
            base.expr,
            case_expr(
                var(&sv),
                alts,
                Some(hs_error("no matching field in record update")),
            ),
        );
        Ok(TypedExpr::scalar(
            vals.into_iter()
                .rev()
                .fold(rebuilt, |acc, (_, v, e)| let_in(v, e, acc)),
        ))
    }

    fn lower_simple_atom(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(lit) = se.child_rule("Literal") {
            return lower_hs_literal(lit);
        }
        if let Some(be) = se.child_rule("BracketedExpr") {
            return self.lower_bracketed_expr(be, env, scope);
        }
        if let Some(le) = se.child_rule("ListExpr") {
            return self.lower_list_expr(le, env, scope);
        }
        if let Some(qn) = se.child_rule("QName") {
            let raw = self.qname(qn);
            match self.builtin_name(&raw).as_str() {
                "True" | "otherwise" => return Ok(TypedExpr::scalar(bool_lit(true))),
                "False" => {
                    return Ok(TypedExpr::scalar(bool_lit(false)));
                }
                "Nothing" | "M.empty" | "empty" => {
                    return Ok(TypedExpr::scalar(make_con(
                        TAG_NOTHING,
                        "Nothing",
                        Vec::new(),
                    )));
                }
                "get" => {
                    let sv = self.fresh_name("_gst");
                    let body = make_con(TAG_TUPLE2, "_Tuple2", vec![var(&sv), var(&sv)]);
                    return Ok(TypedExpr::state_val(self.lift_closure(
                        vec![sv],
                        body,
                        &BTreeSet::new(),
                    )));
                }
                _ => {}
            }
            if let Some(b) = env.get(&raw).cloned() {
                return Ok(match b {
                    Binding::Val {
                        var: v,
                        is_float,
                        is_str,
                    } => TypedExpr {
                        expr: var(v),
                        is_float,
                        is_str,
                        is_state: false,
                    },
                    Binding::LocalFn {
                        sym,
                        caps,
                        arity,
                        ret_float,
                    } => {
                        if arity == 0 {
                            TypedExpr {
                                expr: app(sym, caps.into_iter().map(var).collect()),
                                is_float: ret_float,
                                is_str: false,
                                is_state: false,
                            }
                        } else {
                            TypedExpr::scalar(self.eta_closure(&sym, caps, arity))
                        }
                    }
                });
            }
            if let Some((sym, arity, _)) = self.mod_fns.get(&raw).cloned() {
                let sig = self.fn_sigs.get(&raw);
                let ret_f = sig.is_some_and(|s| s.ret_is_float);
                let ret_st = sig.is_some_and(|s| s.ret_is_state);
                if arity == 0 {
                    return Ok(TypedExpr {
                        expr: app(sym, Vec::new()),
                        is_float: ret_f,
                        is_str: false,
                        is_state: ret_st,
                    });
                }
                return Ok(TypedExpr::scalar(self.eta_closure(&sym, Vec::new(), arity)));
            }
            if let Some((cname, tag, arity)) = self.lookup_ctor(&raw) {
                if arity == 0 {
                    return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
                }
                return Ok(TypedExpr::scalar(self.ctor_eta(&cname, tag, arity)));
            }
            if let Some(builtin_val) = self.lower_hs_builtin_value(&raw, env) {
                return Ok(builtin_val);
            }
            if is_ctor_name(&raw) {
                let tag = self.register_ctor(&raw, 0);
                return Ok(TypedExpr::scalar(make_con(tag, raw, Vec::new())));
            }
            return Ok(match self.imported_sym(&raw) {
                Some(sym) => TypedExpr::scalar(var(sym)),
                None => self.unresolved(&raw),
            });
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_bracketed_expr(
        &mut self,
        be: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let es = be.child_rules("Expr");
        if es.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        // Check section: operator child in BracketedExpr
        let op_opt = be
            .children
            .iter()
            .find(|c| {
                (!c.is_token && (c.kind == "InfixOp" || c.kind == "Sym"))
                    || (c.is_token && c.text == "$")
            })
            .map(|c| {
                let t = c.collect_text().trim().to_owned();
                let t = t
                    .strip_prefix('`')
                    .and_then(|s| s.strip_suffix('`'))
                    .map_or(t.clone(), str::to_owned);
                self.resolve_qual(&t)
            });
        if let Some(op) = op_opt {
            let arg = self.lower_expr(es[0], env, scope)?;
            let left_sec = be.children.iter().position(|c| {
                (!c.is_token && (c.kind == "InfixOp" || c.kind == "Sym"))
                    || (c.is_token && c.text == "$")
            }) < be
                .children
                .iter()
                .position(|c| !c.is_token && c.kind == "Expr");
            let av = self.fresh_name("_sec");
            let av_t = TypedExpr {
                expr: var(&av),
                is_float: arg.is_float,
                is_str: arg.is_str,
                is_state: false,
            };
            let body = if left_sec {
                self.combine_hs_op(av_t, &op, arg, env).expr
            } else {
                self.combine_hs_op(arg, &op, av_t, env).expr
            };
            let mut fvs = BTreeSet::new();
            collect_free_vars(&body, &BTreeSet::from([av.clone()]), &mut fvs);
            let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
            return Ok(TypedExpr::scalar(self.lift_closure_with_caps(
                vec![av],
                body,
                caps,
            )));
        }

        if es.len() == 1 {
            return self.lower_expr(es[0], env, scope);
        }
        let mut items = Vec::with_capacity(es.len());
        for e in es {
            items.push(self.lower_expr(e, env, scope)?.expr);
        }
        Ok(TypedExpr::scalar(self.build_tuple_expr(items)))
    }

    fn lower_list_expr(
        &mut self,
        le: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let quals = le.child_rules("ListQual");
        let es = le.child_rules("Expr");
        if es.is_empty() {
            return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
        }
        if !quals.is_empty() {
            return self.lower_list_comp(es[0], &quals, env, scope);
        }
        if le.has_token("..")
            || le
                .children
                .iter()
                .any(|c| !c.is_token && c.kind == "Sym" && c.collect_text().trim() == "..")
        {
            let start = self.lower_expr(es[0], env, scope)?.expr;
            if es.len() >= 2 {
                let end = self.lower_expr(es[1], env, scope)?.expr;
                let fn_sym = self.ensure_rt_enum_to();
                return Ok(TypedExpr::scalar(app(fn_sym, vec![start, end])));
            }
            let fn_sym = self.ensure_rt_enum_from();
            return Ok(TypedExpr::scalar(app(fn_sym, vec![start])));
        }

        let mut cur = make_con(TAG_NIL, "Nil", Vec::new());
        for e in es.into_iter().rev() {
            let v = self.lower_expr(e, env, scope)?.expr;
            cur = make_con(TAG_CONS, "Cons", vec![v, cur]);
        }
        Ok(TypedExpr::scalar(cur))
    }

    fn lower_list_comp(
        &mut self,
        head_e: &CstNode,
        quals: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if quals.is_empty() {
            let v = self.lower_expr(head_e, env, scope)?.expr;
            return Ok(TypedExpr::scalar(make_con(
                TAG_CONS,
                "Cons",
                vec![v, make_con(TAG_NIL, "Nil", Vec::new())],
            )));
        }
        let q = quals[0];
        let rest = &quals[1..];
        if let Some(blk) = q.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.lower_let_decls_in(&decls, head_e, rest, true, env, scope);
        }
        let q_es = q.child_rules("Expr");
        if q_es.len() >= 2 {
            // Generator `pat <- list`
            let pat = self.lower_pat_node(q_es[0])?;
            let list_expr = self.lower_expr(q_es[1], env, scope)?.expr;
            let gv = self.fresh_name("_gq");
            let mut s2 = scope.clone();
            s2.insert(gv.clone());
            let body_expr = if let Pat::Var(ref raw) = pat {
                let mut env2 = env.clone();
                env2.insert(
                    raw.clone(),
                    Binding::Val {
                        var: gv.clone(),
                        is_float: false,
                        is_str: false,
                    },
                );
                self.lower_list_comp(head_e, rest, &env2, &s2)?.expr
            } else {
                let head_c = head_e.clone();
                let rest_c: Vec<CstNode> = rest.iter().map(|n| (*n).clone()).collect();
                let oe = env.clone();
                let ctx_c = self.clone();
                let arm: PatArm<'static> = (
                    pat,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        let mut sub = ctx_c;
                        sub.shared.borrow_mut().fresh = fr.clone();
                        let mut env2 = oe;
                        for (k, v) in p_env {
                            env2.insert(
                                k.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float: false,
                                    is_str: false,
                                },
                            );
                        }
                        let rest_refs: Vec<&CstNode> = rest_c.iter().collect();
                        let e = sub
                            .lower_list_comp(&head_c, &rest_refs, &env2, p_scope)
                            .map(|t| t.expr)
                            .unwrap_or_else(|_| make_con(TAG_NIL, "Nil", Vec::new()));
                        *fr = sub.shared.borrow().fresh.clone();
                        e
                    }),
                );
                let empty = BTreeMap::new();
                let mut fr = self.shared.borrow().fresh.clone();
                let res = compile_pat_arms(&gv, vec![arm], &empty, &s2, &mut fr);
                self.shared.borrow_mut().fresh = fr;
                res
            };
            let fun_clos = self.lift_closure(vec![gv], body_expr, scope);
            let cm = self.ensure_rt_concat_map();
            return Ok(TypedExpr::scalar(app(cm, vec![fun_clos, list_expr])));
        }
        // Boolean guard
        let cond = self.lower_expr(q_es[0], env, scope)?.expr;
        let inner = self.lower_list_comp(head_e, rest, env, scope)?.expr;
        Ok(TypedExpr::scalar(if_else(
            cond,
            inner,
            make_con(TAG_NIL, "Nil", Vec::new()),
        )))
    }

    fn lower_let_decls_in(
        &mut self,
        decls: &[&CstNode],
        tail_node: &CstNode,
        comp_rest: &[&CstNode],
        is_comp: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // Pre-scan local TypeSigs
        let mut local_sigs: BTreeMap<String, FnSig> = BTreeMap::new();
        for d in decls {
            if let Some(ts) = d.child_rule("TypeSig") {
                let sig = parse_fn_sig(ts.child_rule("TypeExpr"));
                for vn in ts.child_rules("VarName") {
                    local_sigs.insert(clean_hs_name(vn), sig.clone());
                }
            }
        }
        self.lower_let_seq(
            decls,
            &local_sigs,
            tail_node,
            comp_rest,
            is_comp,
            env,
            scope,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_let_seq(
        &mut self,
        decls: &[&CstNode],
        local_sigs: &BTreeMap<String, FnSig>,
        tail_node: &CstNode,
        comp_rest: &[&CstNode],
        is_comp: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if decls.is_empty() {
            return if is_comp {
                self.lower_list_comp(tail_node, comp_rest, env, scope)
            } else {
                self.lower_expr(tail_node, env, scope)
            };
        }
        let d = decls[0];
        if let Some(fb) = d.child_rule("FunBind") {
            let fba = fb.child_rule("FunBindAt").unwrap();
            let lhs = fba.child_rule("LhsExpr").unwrap();
            if let Some((head, arity)) = funbind_head_and_arity(fb)
                && arity > 0
            {
                let mut group = vec![fb];
                let mut skip = 1;
                while skip < decls.len() {
                    if let Some(fb2) = decls[skip].child_rule("FunBind")
                        && funbind_head_and_arity(fb2).is_some_and(|(h2, _)| h2 == head)
                    {
                        group.push(fb2);
                        skip += 1;
                    } else {
                        break;
                    }
                }
                let mut env2 = env.clone();
                let sig = local_sigs.get(&head).cloned().unwrap_or_default();
                let sym = self.fresh_name(&format!("{}__{}", self.mod_name, clean_hs_sym(&head)));
                let pvars: Vec<String> = (0..arity)
                    .map(|k| self.fresh_name(&format!("_{}_la{k}", clean_hs_sym(&head))))
                    .collect();
                let mut inner_scope = scope.clone();
                for pv in &pvars {
                    inner_scope.insert(pv.clone());
                }
                env2.insert(
                    head.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: Vec::new(),
                        arity,
                        ret_float: sig.ret_is_float,
                    },
                );
                let tmp_body = self.lower_clause_list(
                    &group,
                    &pvars,
                    &sig.param_is_float,
                    &sig.param_is_string,
                    &env2,
                    &inner_scope,
                )?;
                let bound: BTreeSet<String> = pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &bound, &mut fvs);
                let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();
                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    env2.insert(
                        head,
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
                        &sig.param_is_string,
                        &env2,
                        &inner_scope,
                    )?
                };
                let mut full_params = caps;
                full_params.extend(pvars);
                self.shared
                    .borrow_mut()
                    .funcs
                    .push(simple_fn(sym, false, full_params, final_body));
                return self.lower_let_seq(
                    &decls[skip..],
                    local_sigs,
                    tail_node,
                    comp_rest,
                    is_comp,
                    &env2,
                    scope,
                );
            }

            // 0-arg pattern or variable binding
            let rhs_t = self.lower_fun_rhs(
                fba.child_rule("FunRhs").unwrap(),
                fba.child_rule("WhereClause"),
                env,
                scope,
            )?;
            let rhs_e = TypedExpr::scalar(rhs_t);
            let pat = self.lower_pat_lhs(lhs)?;
            if let Pat::Var(ref raw) = pat {
                let vn = self.fresh_name(&format!("_{}", clean_hs_sym(raw)));
                let mut env2 = env.clone();
                let is_flt = local_sigs.get(raw).is_some_and(|s| s.ret_is_float);
                let is_str = rhs_e.is_str;
                env2.insert(
                    raw.clone(),
                    Binding::Val {
                        var: vn.clone(),
                        is_float: is_flt,
                        is_str,
                    },
                );
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let tail = self.lower_let_seq(
                    &decls[1..],
                    local_sigs,
                    tail_node,
                    comp_rest,
                    is_comp,
                    &env2,
                    &s2,
                )?;
                return Ok(TypedExpr {
                    expr: let_in(vn, rhs_e.expr, tail.expr),
                    is_float: tail.is_float,
                    is_str: tail.is_str,
                    is_state: tail.is_state,
                });
            }
            let sv = self.fresh_name("_lpat");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let rest_decls: Vec<CstNode> = decls[1..].iter().map(|n| (*n).clone()).collect();
            let sigs_c = local_sigs.clone();
            let tail_c = tail_node.clone();
            let comp_c: Vec<CstNode> = comp_rest.iter().map(|n| (*n).clone()).collect();
            let oe = env.clone();
            let ctx_c = self.clone();
            let arm: PatArm<'static> = (
                pat,
                None,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = ctx_c;
                    sub.shared.borrow_mut().fresh = fr.clone();
                    let mut env2 = oe;
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                                is_str: false,
                            },
                        );
                    }
                    let drefs: Vec<&CstNode> = rest_decls.iter().collect();
                    let crefs: Vec<&CstNode> = comp_c.iter().collect();
                    let e = sub
                        .lower_let_seq(&drefs, &sigs_c, &tail_c, &crefs, is_comp, &env2, p_scope)
                        .map(|t| t.expr)
                        .unwrap_or_else(|_| unit());
                    *fr = sub.shared.borrow().fresh.clone();
                    e
                }),
            );
            let empty = BTreeMap::new();
            let mut fr = self.shared.borrow().fresh.clone();
            let body = compile_pat_arms(&sv, vec![arm], &empty, &s2, &mut fr);
            self.shared.borrow_mut().fresh = fr;
            return Ok(TypedExpr::scalar(let_in(sv, rhs_e.expr, body)));
        }
        self.lower_let_seq(
            &decls[1..],
            local_sigs,
            tail_node,
            comp_rest,
            is_comp,
            env,
            scope,
        )
    }

    fn lower_let_expr(
        &mut self,
        le: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let blk = le.child_rule("Block").unwrap();
        let decls = blk.child_rules("LetDecl");
        let tail = le.child_rule("Expr").unwrap();
        self.lower_let_decls_in(&decls, tail, &[], false, env, scope)
    }

    fn lower_if_expr(
        &mut self,
        ife: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let guards = ife.child_rules("GuardedCaseRhs");
        if !guards.is_empty() {
            let mut acc = TypedExpr::scalar(int(0));
            for g in guards.into_iter().rev() {
                let es = g.child_rules("Expr");
                if es.len() < 2 {
                    continue;
                }
                let body = self.lower_expr(es[1], env, scope)?;
                if es[0].collect_text().trim() == "otherwise" {
                    acc = body;
                } else {
                    let cond = self.lower_expr(es[0], env, scope)?.expr;
                    let is_f = body.is_float || acc.is_float;
                    let be = hs_promote_lit(body.expr, body.is_float, is_f);
                    let ae = hs_promote_lit(acc.expr, acc.is_float, is_f);
                    acc = TypedExpr {
                        expr: if_else(cond, be, ae),
                        is_float: is_f,
                        is_str: body.is_str || acc.is_str,
                        is_state: body.is_state || acc.is_state,
                    };
                }
            }
            return Ok(acc);
        }
        let es = ife.child_rules("Expr");
        let c = self.lower_expr(es[0], env, scope)?.expr;
        let t = self.lower_expr(es[1], env, scope)?;
        let e = self.lower_expr(es[2], env, scope)?;
        let is_f = t.is_float || e.is_float;
        let te = hs_promote_lit(t.expr, t.is_float, is_f);
        let ee = hs_promote_lit(e.expr, e.is_float, is_f);
        Ok(TypedExpr {
            expr: if_else(c, te, ee),
            is_float: is_f,
            is_str: t.is_str || e.is_str,
            is_state: t.is_state || e.is_state,
        })
    }

    fn lower_lam_expr(
        &mut self,
        lam: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(blk) = lam.child_rule("Block") {
            let sv = self.fresh_name("_lcase");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let alts = blk.child_rules("CaseAlt");
            let body = self.lower_case_alts_on_var(&sv, &alts, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![sv], body, scope)));
        }
        let lpats = lam.child_rules("LamPat");
        let body_node = lam.child_rule("Expr").unwrap();
        let mut parsed_pats = Vec::with_capacity(lpats.len());
        let mut pvars = Vec::with_capacity(lpats.len());
        let mut s2 = scope.clone();
        for (idx, lp) in lpats.iter().enumerate() {
            let p = self.lower_lam_pat(lp)?;
            let pv = match &p {
                Pat::Var(raw) => self.fresh_name(&format!("_{}", clean_hs_sym(raw))),
                _ => self.fresh_name(&format!("_lp{idx}")),
            };
            s2.insert(pv.clone());
            pvars.push(pv);
            parsed_pats.push(p);
        }

        if parsed_pats
            .iter()
            .all(|p| matches!(p, Pat::Var(_) | Pat::Wild))
        {
            let mut env2 = env.clone();
            for (pat, pv) in parsed_pats.iter().zip(pvars.iter()) {
                if let Pat::Var(raw) = pat {
                    env2.insert(
                        raw.clone(),
                        Binding::Val {
                            var: pv.clone(),
                            is_float: false,
                            is_str: false,
                        },
                    );
                }
            }
            let body = self.lower_expr(body_node, &env2, &s2)?.expr;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)));
        }

        // Pattern parameters (e.g. `\m (k, v) -> ...`)
        let mut env2 = env.clone();
        let mut wrap_items: Vec<(String, Pat)> = Vec::new();
        for (pat, pv) in parsed_pats.into_iter().zip(pvars.iter()) {
            match pat {
                Pat::Var(raw) => {
                    env2.insert(
                        raw,
                        Binding::Val {
                            var: pv.clone(),
                            is_float: false,
                            is_str: false,
                        },
                    );
                }
                Pat::Wild => {}
                other => wrap_items.push((pv.clone(), other)),
            }
        }
        let body = self.lower_lam_pat_wrappers(&wrap_items, body_node, &env2, &s2)?;
        Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)))
    }

    fn lower_lam_pat_wrappers(
        &mut self,
        wraps: &[(String, Pat)],
        body_node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if wraps.is_empty() {
            return Ok(self.lower_expr(body_node, env, scope)?.expr);
        }
        let (sv, pat) = &wraps[0];
        let rest_w: Vec<(String, Pat)> = wraps[1..].to_vec();
        let bn_c = body_node.clone();
        let oe = env.clone();
        let ctx_c = self.clone();
        let arm: PatArm<'static> = (
            pat.clone(),
            None,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = ctx_c;
                sub.shared.borrow_mut().fresh = fr.clone();
                let mut env2 = oe;
                for (k, v) in p_env {
                    env2.insert(
                        k.clone(),
                        Binding::Val {
                            var: v.clone(),
                            is_float: false,
                            is_str: false,
                        },
                    );
                }
                let e = sub
                    .lower_lam_pat_wrappers(&rest_w, &bn_c, &env2, p_scope)
                    .unwrap_or_else(|_| unit());
                *fr = sub.shared.borrow().fresh.clone();
                e
            }),
        );
        let empty = BTreeMap::new();
        let mut fr = self.shared.borrow().fresh.clone();
        let res = compile_pat_arms(sv, vec![arm], &empty, scope, &mut fr);
        self.shared.borrow_mut().fresh = fr;
        Ok(res)
    }

    fn lower_case_expr(
        &mut self,
        ce: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let scrut = self
            .lower_expr(ce.child_rule("Expr").unwrap(), env, scope)?
            .expr;
        let alts = ce.child_rule("Block").unwrap().child_rules("CaseAlt");
        let sv = self.fresh_name("_c");
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let body = self.lower_case_alts_on_var(&sv, &alts, env, &s2)?;
        Ok(TypedExpr::scalar(let_in(sv, scrut, body)))
    }

    fn lower_case_alts_on_var(
        &mut self,
        sv: &str,
        alts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let mut parsed_arms = Vec::with_capacity(alts.len());
        let mut list_depth = 0usize;
        for alt in alts {
            let ca = alt.child_rule("CaseAltAt").unwrap();
            let pat = self.lower_pat_node(ca.child_rule("OpExpr").unwrap())?;
            list_depth = list_depth.max(pat_list_depth(&pat));
            let rhs = ca.child_rule("CaseRhs").unwrap();
            let wc = ca.child_rule("WhereClause");
            parsed_arms.push((pat, rhs, wc));
        }

        let scrut_v = if list_depth > 0 {
            self.fresh_name("_cf")
        } else {
            sv.to_owned()
        };
        let mut s2 = scope.clone();
        s2.insert(scrut_v.clone());

        let mut arms: Vec<PatArm<'static>> = Vec::new();
        for (pat, rhs, wc) in parsed_arms {
            if let Some(e) = rhs.child_rule("Expr") {
                let e_c = e.clone();
                let wc_c = wc.cloned();
                let oe = env.clone();
                let ctx_c = self.clone();
                arms.push((
                    pat,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        let mut sub = ctx_c;
                        sub.shared.borrow_mut().fresh = fr.clone();
                        let mut env2 = oe;
                        for (k, v) in p_env {
                            env2.insert(
                                k.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float: false,
                                    is_str: false,
                                },
                            );
                        }
                        if let Some(w) = &wc_c
                            && let Some(blk) = w.child_rule("BlockAfter")
                            && let Ok(e2) = sub.lower_where_block(blk, &env2, p_scope)
                        {
                            env2 = e2;
                        }
                        let ex = sub
                            .lower_expr(&e_c, &env2, p_scope)
                            .map(|t| t.expr)
                            .unwrap_or_else(|_| unit());
                        *fr = sub.shared.borrow().fresh.clone();
                        ex
                    }),
                ));
            } else {
                for gr in rhs.child_rules("GuardedCaseRhs") {
                    let es = gr.child_rules("Expr");
                    let cond_n = es[0].clone();
                    let body_n = es[1].clone();
                    let wc_c = wc.cloned();
                    type GuardFn = Box<
                        dyn FnOnce(
                            &BTreeMap<String, String>,
                            &BTreeSet<String>,
                            &mut Fresh,
                        ) -> FrontendExpr,
                    >;
                    let guard_opt: Option<GuardFn> = if cond_n.collect_text().trim() == "otherwise"
                    {
                        None
                    } else {
                        let oe_g = env.clone();
                        let ctx_g = self.clone();
                        let cn = cond_n.clone();
                        Some(Box::new(move |p_env, p_scope, fr| {
                            let mut sub = ctx_g;
                            sub.shared.borrow_mut().fresh = fr.clone();
                            let mut env2 = oe_g;
                            for (k, v) in p_env {
                                env2.insert(
                                    k.clone(),
                                    Binding::Val {
                                        var: v.clone(),
                                        is_float: false,
                                        is_str: false,
                                    },
                                );
                            }
                            let ex = sub
                                .lower_expr(&cn, &env2, p_scope)
                                .map(|t| t.expr)
                                .unwrap_or_else(|_| bool_lit(false));
                            *fr = sub.shared.borrow().fresh.clone();
                            ex
                        }))
                    };
                    let oe_b = env.clone();
                    let ctx_b = self.clone();
                    arms.push((
                        pat.clone(),
                        guard_opt,
                        Box::new(move |p_env, p_scope, fr| {
                            let mut sub = ctx_b;
                            sub.shared.borrow_mut().fresh = fr.clone();
                            let mut env2 = oe_b;
                            for (k, v) in p_env {
                                env2.insert(
                                    k.clone(),
                                    Binding::Val {
                                        var: v.clone(),
                                        is_float: false,
                                        is_str: false,
                                    },
                                );
                            }
                            if let Some(w) = &wc_c
                                && let Some(blk) = w.child_rule("BlockAfter")
                                && let Ok(e2) = sub.lower_where_block(blk, &env2, p_scope)
                            {
                                env2 = e2;
                            }
                            let ex = sub
                                .lower_expr(&body_n, &env2, p_scope)
                                .map(|t| t.expr)
                                .unwrap_or_else(|_| unit());
                            *fr = sub.shared.borrow().fresh.clone();
                            ex
                        }),
                    ));
                }
            }
        }
        let empty = BTreeMap::new();
        let mut fr = self.shared.borrow().fresh.clone();
        let compiled = compile_pat_arms(&scrut_v, arms, &empty, &s2, &mut fr);
        self.shared.borrow_mut().fresh = fr;
        if list_depth == 0 {
            Ok(compiled)
        } else {
            let forced = if list_depth == 1 {
                let fl = self.ensure_rt_force_list();
                app(fl, vec![var(sv)])
            } else {
                let fln = self.ensure_rt_force_list_n();
                app(fln, vec![var(sv), int(list_depth as i64)])
            };
            Ok(let_in(scrut_v, forced, compiled))
        }
    }

    fn lower_do_expr(
        &mut self,
        de: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let blk = de.child_rule("Block").unwrap();
        let stmts = blk.child_rules("DoStmt");
        match self.monad_mode {
            MonadMode::State => {
                let sv = self.fresh_name("_st");
                let mut env2 = env.clone();
                env2.insert(
                    "__state_var".to_owned(),
                    Binding::Val {
                        var: sv.clone(),
                        is_float: false,
                        is_str: false,
                    },
                );
                let mut s2 = scope.clone();
                s2.insert(sv.clone());
                let body = self.lower_state_do(&stmts, &sv, &env2, &s2)?;
                Ok(TypedExpr::scalar(self.lift_closure(vec![sv], body, scope)))
            }
            MonadMode::Parser => self.lower_monad_do(&stmts, env, scope),
            MonadMode::Io => self.lower_io_do(&stmts, env, scope),
        }
    }

    fn lower_state_do(
        &mut self,
        stmts: &[&CstNode],
        cur_st: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if stmts.is_empty() {
            return Ok(make_con(TAG_TUPLE2, "_Tuple2", vec![unit(), var(cur_st)]));
        }
        let st = stmts[0];
        let rest = &stmts[1..];
        if let Some(pbs) = st.child_rule("PatBindStmt") {
            let es = pbs.child_rules("Expr");
            let pat = self.lower_pat_node(es[0])?;
            let act_e = self.lower_expr(es[1], env, scope)?.expr;
            let pv = self.fresh_name("_sr");
            let b = self.do_pat_binding(&pat, env, scope, false, false);
            let val_v = b.bv.clone();
            let st2 = self.fresh_name("_st2");
            let mut env2 = b.env;
            env2.insert(
                "__state_var".to_owned(),
                Binding::Val {
                    var: st2.clone(),
                    is_float: false,
                    is_str: false,
                },
            );
            let mut s2 = b.scope;
            s2.insert(st2.clone());
            let tail = self.lower_state_do(rest, &st2, &env2, &s2)?;
            let tail = self.wrap_do_match(&val_v, b.matcher, tail, &s2);
            return Ok(let_in(
                &pv,
                call_closure(act_e, vec![var(cur_st)]),
                case_expr(
                    var(&pv),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![val_v, st2],
                        body: tail,
                    }],
                    None,
                ),
            ));
        }
        let Some(e) = st.child_rule("Expr") else {
            return self.lower_state_do(rest, cur_st, env, scope);
        };
        let head_e = self.lower_expr(e, env, scope)?.expr;
        if rest.is_empty() {
            return Ok(call_closure(head_e, vec![var(cur_st)]));
        }
        let pv = self.fresh_name("_sr");
        let uv = self.fresh_name("_u");
        let st2 = self.fresh_name("_st2");
        let mut env2 = env.clone();
        env2.insert(
            "__state_var".to_owned(),
            Binding::Val {
                var: st2.clone(),
                is_float: false,
                is_str: false,
            },
        );
        let mut s2 = scope.clone();
        s2.insert(st2.clone());
        let tail = self.lower_state_do(rest, &st2, &env2, &s2)?;
        Ok(let_in(
            &pv,
            call_closure(head_e, vec![var(cur_st)]),
            case_expr(
                var(&pv),
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: vec![uv, st2],
                    body: tail,
                }],
                None,
            ),
        ))
    }

    fn lower_monad_do(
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
        if let Some(blk) = st.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.lower_monad_let(&decls, rest, env, scope);
        }
        if let Some(pbs) = st.child_rule("PatBindStmt") {
            let es = pbs.child_rules("Expr");
            let pat = self.lower_pat_node(es[0])?;
            let act_e = self.lower_expr(es[1], env, scope)?;
            let b = self.do_pat_binding(&pat, env, scope, false, false);
            let tail = self.lower_monad_do(rest, &b.env, &b.scope)?;
            let body = self.wrap_do_match(&b.bv, b.matcher, tail.expr, &b.scope);
            let k_clos = self.lift_closure(vec![b.bv], body, scope);
            return Ok(self.combine_hs_op(act_e, ">>=", TypedExpr::scalar(k_clos), env));
        }
        if let Some(e) = st.child_rule("Expr") {
            let head = self.lower_expr(e, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let uv = self.fresh_name("_mu");
            let tail = self.lower_monad_do(rest, env, scope)?;
            let k_clos = self.lift_closure(vec![uv], tail.expr, scope);
            return Ok(self.combine_hs_op(head, ">>=", TypedExpr::scalar(k_clos), env));
        }
        self.lower_monad_do(rest, env, scope)
    }

    fn lower_monad_let(
        &mut self,
        decls: &[&CstNode],
        rest_stmts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_do_let(false, decls, rest_stmts, env, scope)
    }

    fn lower_do_let(
        &mut self,
        is_io: bool,
        decls: &[&CstNode],
        rest_stmts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if decls.is_empty() {
            return if is_io {
                self.lower_io_do(rest_stmts, env, scope)
            } else {
                self.lower_monad_do(rest_stmts, env, scope)
            };
        }
        let d = decls[0];
        if let Some(fb) = d.child_rule("FunBind") {
            let fba = fb.child_rule("FunBindAt").unwrap();
            let lhs = fba.child_rule("LhsExpr").unwrap();
            let rhs = self.lower_fun_rhs(
                fba.child_rule("FunRhs").unwrap(),
                fba.child_rule("WhereClause"),
                env,
                scope,
            )?;
            let pat = self.lower_pat_lhs(lhs)?;
            if let Pat::Var(raw) = pat {
                let vn = self.fresh_name(&format!("_{}", clean_hs_sym(&raw)));
                let mut env2 = env.clone();
                env2.insert(
                    raw,
                    Binding::Val {
                        var: vn.clone(),
                        is_float: false,
                        is_str: false,
                    },
                );
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let tail = self.lower_do_let(is_io, &decls[1..], rest_stmts, &env2, &s2)?;
                return Ok(TypedExpr {
                    expr: let_in(vn, rhs, tail.expr),
                    is_float: tail.is_float,
                    is_str: tail.is_str,
                    is_state: tail.is_state,
                });
            }
            let sv = self.fresh_name("_dlp");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let tail_decls: Vec<CstNode> = decls[1..].iter().copied().cloned().collect();
            let tail_stmts: Vec<CstNode> = rest_stmts.iter().copied().cloned().collect();
            let oe = env.clone();
            let ctx_c = self.clone();
            let is_st = std::cell::Cell::new(false);
            let is_fl = std::cell::Cell::new(false);
            let is_tx = std::cell::Cell::new(false);
            let st_c = &is_st;
            let fl_c = &is_fl;
            let tx_c = &is_tx;
            let mut fr = self.shared.borrow().fresh.clone();
            let arm: PatArm<'_> = (
                pat,
                None,
                Box::new(move |p_env, p_scope, inner_fr| {
                    let mut sub = ctx_c;
                    sub.shared.borrow_mut().fresh = inner_fr.clone();
                    let mut env2 = oe;
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                                is_str: false,
                            },
                        );
                    }
                    let td_refs: Vec<&CstNode> = tail_decls.iter().collect();
                    let ts_refs: Vec<&CstNode> = tail_stmts.iter().collect();
                    let t = sub
                        .lower_do_let(is_io, &td_refs, &ts_refs, &env2, p_scope)
                        .unwrap_or_else(|_| TypedExpr::scalar(unit()));
                    st_c.set(t.is_state);
                    fl_c.set(t.is_float);
                    tx_c.set(t.is_str);
                    *inner_fr = sub.shared.borrow().fresh.clone();
                    t.expr
                }),
            );
            let empty = BTreeMap::new();
            let matched = compile_pat_arms(&sv, vec![arm], &empty, &s2, &mut fr);
            self.shared.borrow_mut().fresh = fr;
            return Ok(TypedExpr {
                expr: let_in(sv, rhs, matched),
                is_float: is_fl.get(),
                is_str: is_tx.get(),
                is_state: is_st.get(),
            });
        }
        self.lower_do_let(is_io, &decls[1..], rest_stmts, env, scope)
    }

    fn lower_io_do(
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
        if let Some(blk) = st.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.lower_io_let(&decls, rest, env, scope);
        }
        if let Some(pbs) = st.child_rule("PatBindStmt") {
            let es = pbs.child_rules("Expr");
            let pat = self.lower_pat_node(es[0])?;
            let rhs = self.lower_expr(es[1], env, scope)?;
            let b = self.do_pat_binding(&pat, env, scope, rhs.is_float, rhs.is_str);
            let tail = self.lower_io_do(rest, &b.env, &b.scope)?;
            let body = self.wrap_do_match(&b.bv, b.matcher, tail.expr, &b.scope);
            return Ok(TypedExpr {
                expr: let_in(b.bv, rhs.expr, body),
                is_float: tail.is_float,
                is_str: tail.is_str,
                is_state: tail.is_state,
            });
        }
        if let Some(e) = st.child_rule("Expr") {
            let head = self.lower_expr(e, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let uv = self.fresh_name("_seq");
            let tail = self.lower_io_do(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(uv, head.expr, tail.expr),
                is_float: tail.is_float,
                is_str: tail.is_str,
                is_state: tail.is_state,
            });
        }
        self.lower_io_do(rest, env, scope)
    }

    /// Names the value of a `do` binding `p <- e`. A variable is bound directly; the
    /// variables of any other pattern get fresh names that `wrap_do_match` binds after
    /// matching (ADR 0048).
    fn do_pat_binding(
        &mut self,
        pat: &Pat,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        is_float: bool,
        is_str: bool,
    ) -> DoPatBinding {
        let bv = match pat {
            Pat::Var(raw) => self.fresh_name(&format!("_{}", clean_hs_sym(raw))),
            _ => self.fresh_name("_dpb"),
        };
        let renames: Vec<(String, String)> = match pat {
            Pat::Var(raw) => vec![(raw.clone(), bv.clone())],
            _ => pat_vars(pat)
                .into_iter()
                .map(|raw| {
                    let v = self.fresh_name(&format!("_{}", clean_hs_sym(&raw)));
                    (raw, v)
                })
                .collect(),
        };
        let mut env2 = env.clone();
        env2.extend(renames.iter().map(|(raw, v)| {
            (
                raw.clone(),
                Binding::Val {
                    var: v.clone(),
                    is_float,
                    is_str,
                },
            )
        }));
        let mut scope2 = scope.clone();
        scope2.insert(bv.clone());
        scope2.extend(renames.iter().map(|(_, v)| v.clone()));
        let matcher = match pat {
            Pat::Var(_) | Pat::Wild => None,
            _ => Some((pat.clone(), renames)),
        };
        DoPatBinding {
            bv,
            env: env2,
            scope: scope2,
            matcher,
        }
    }

    /// Matches the value `bv` of a `do` binding against its pattern before `tail`, and
    /// stops with a runtime error when it does not match (ADR 0048).
    fn wrap_do_match(
        &mut self,
        bv: &str,
        matcher: Option<(Pat, Vec<(String, String)>)>,
        tail: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        let Some((pat, renames)) = matcher else {
            return tail;
        };
        let on_match: PatArm<'_> = (
            pat,
            None,
            Box::new(move |p_env, _, _| {
                renames.iter().rev().fold(tail, |acc, (raw, v)| {
                    let src = p_env.get(raw).cloned().unwrap_or_else(|| raw.clone());
                    let_in(v, var(src), acc)
                })
            }),
        );
        let on_fail: PatArm<'_> = (
            Pat::Wild,
            None,
            Box::new(|_, _, _| hs_error("pattern match failure in do expression")),
        );
        let mut fr = self.shared.borrow().fresh.clone();
        let matched = compile_pat_arms(
            bv,
            vec![on_match, on_fail],
            &BTreeMap::new(),
            scope,
            &mut fr,
        );
        self.shared.borrow_mut().fresh = fr;
        matched
    }

    fn lower_io_let(
        &mut self,
        decls: &[&CstNode],
        rest_stmts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_do_let(true, decls, rest_stmts, env, scope)
    }

    // ---- Patterns ----

    fn extract_lhs_pats(&mut self, lhs: &CstNode) -> Result<(String, Vec<Pat>), String> {
        let aes = lhs.child_rules("AppExpr");
        let ops = lhs.child_rules("InfixOp");
        if !ops.is_empty() && aes.len() >= 2 {
            let op_name = ops[0].collect_text().trim().to_owned();
            let p0 = self.lower_pat_app(aes[0])?;
            let p1 = self.lower_pat_app(aes[1])?;
            return Ok((op_name, vec![p0, p1]));
        }
        let ae = aes[0];
        let ses = ae.child_rules("SimpleExpr");
        if ses.len() <= 1 {
            let p0 = ses
                .first()
                .map(|s| self.lower_simple_pat(s))
                .transpose()?
                .unwrap_or(Pat::Wild);
            return Ok((String::new(), vec![p0]));
        }
        let head = ses[0]
            .child_rule("QName")
            .map(|q| self.qname(q))
            .unwrap_or_default();
        let mut pats = Vec::with_capacity(ses.len() - 1);
        for s in &ses[1..] {
            pats.push(self.lower_simple_pat(s)?);
        }
        Ok((head, pats))
    }

    fn lower_pat_lhs(&mut self, lhs: &CstNode) -> Result<Pat, String> {
        let (_, mut ps) = self.extract_lhs_pats(lhs)?;
        Ok(if ps.len() == 1 {
            ps.pop().unwrap()
        } else {
            self.build_tuple_pat(ps)
        })
    }

    fn lower_pat_node(&mut self, e: &CstNode) -> Result<Pat, String> {
        let oe = e.child_rule("OpExpr").unwrap_or(e);
        let nts = oe.child_rules("NegTerm");
        if nts.is_empty() {
            return Ok(Pat::Wild);
        }
        let mut ops = Vec::new();
        for ch in &oe.children {
            if !ch.is_token && ch.kind == "InfixOp" {
                ops.push(ch.collect_text().trim().to_owned());
            }
        }
        if !ops.is_empty() && ops[0] == ":" && nts.len() >= 2 {
            let head_p = self.lower_pat_app(nts[0].child_rule("AppExpr").unwrap())?;
            let mut rest_p =
                self.lower_pat_app(nts.last().unwrap().child_rule("AppExpr").unwrap())?;
            for i in (1..ops.len()).rev() {
                if ops[i] == ":" {
                    let mid = self.lower_pat_app(nts[i].child_rule("AppExpr").unwrap())?;
                    rest_p = Pat::Con {
                        ctor: "Cons".to_owned(),
                        tag: TAG_CONS,
                        args: vec![mid, rest_p],
                    };
                }
            }
            return Ok(Pat::Con {
                ctor: "Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![head_p, rest_p],
            });
        }
        let ae = nts[0].child_rule("AppExpr").unwrap();
        let is_neg = nts[0].has_token("-") || nts[0].child_rule("Sym").is_some();
        let mut p = self.lower_pat_app(ae)?;
        if is_neg && let Pat::Int(n) = p {
            p = Pat::Int(-n);
        }
        Ok(p)
    }

    fn lower_pat_app(&mut self, ae: &CstNode) -> Result<Pat, String> {
        let ses = ae.child_rules("SimpleExpr");
        if ses.is_empty() {
            return Ok(Pat::Wild);
        }
        if ses.len() == 1 {
            return self.lower_simple_pat(ses[0]);
        }
        let cname = ses[0]
            .child_rule("QName")
            .map(|q| self.qname(q))
            .unwrap_or_default();
        let mut args = Vec::with_capacity(ses.len() - 1);
        for s in &ses[1..] {
            args.push(self.lower_simple_pat(s)?);
        }
        Ok(self.make_ctor_pat(&cname, args))
    }

    fn lower_lam_pat(&mut self, lp: &CstNode) -> Result<Pat, String> {
        if let Some(ap) = lp.child_rule("AsPat") {
            return self.lower_as_pat(ap);
        }
        if lp.child_rule("Underscore").is_some() {
            return Ok(Pat::Wild);
        }
        if let Some(lit) = lp.child_rule("Literal") {
            return literal_to_pat(lit);
        }
        if let Some(be) = lp.child_rule("BracketedExpr") {
            return self.lower_bracketed_pat(be);
        }
        if let Some(le) = lp.child_rule("ListExpr") {
            return self.lower_list_pat(le);
        }
        if let Some(qn) = lp.child_rule("QName") {
            return Ok(self.name_to_pat(&self.qname(qn)));
        }
        Ok(Pat::Wild)
    }

    /// `v@p`: binds the matched value to `v` and matches `p` (ADR 0048).
    fn lower_as_pat(&mut self, ap: &CstNode) -> Result<Pat, String> {
        let v = ap
            .child_rule("VarId")
            .map(|n| n.collect_text().trim().to_owned())
            .unwrap_or_default();
        let inner = match ap.child_rule("SimpleExpr") {
            Some(se) => self.lower_simple_pat(se)?,
            None => Pat::Wild,
        };
        Ok(Pat::As(v, Box::new(inner)))
    }

    /// `C {f = p}`: the pattern of `C` with `p` at the position of `f` and `_` elsewhere
    /// (ADR 0048).
    fn lower_record_pat(&mut self, se: &CstNode, rb: &CstNode) -> Result<Pat, String> {
        let c = se
            .child_rule("QName")
            .map(|q| self.qname(q))
            .unwrap_or_default();
        let (cname, tag, fields) = self.record_ctor(&c)?;
        let binds = self.field_binds(rb);
        if let Some((n, _)) = binds.iter().find(|(n, _)| !fields.contains(n)) {
            return Err(format!("constructor '{c}' has no field '{n}'"));
        }
        let args = fields
            .iter()
            .map(|f| match binds.iter().find(|(n, _)| n == f) {
                Some((_, e)) => self.lower_pat_node(e),
                None => Ok(Pat::Wild),
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Pat::Con {
            ctor: cname,
            tag,
            args,
        })
    }

    fn lower_simple_pat(&mut self, se: &CstNode) -> Result<Pat, String> {
        if let Some(ap) = se.child_rule("AsPat") {
            return self.lower_as_pat(ap);
        }
        if let Some(rb) = se.child_rule("RecordBraces") {
            return self.lower_record_pat(se, rb);
        }
        if se.child_rule("Underscore").is_some() {
            return Ok(Pat::Wild);
        }
        if let Some(lit) = se.child_rule("Literal") {
            return literal_to_pat(lit);
        }
        if let Some(be) = se.child_rule("BracketedExpr") {
            return self.lower_bracketed_pat(be);
        }
        if let Some(le) = se.child_rule("ListExpr") {
            return self.lower_list_pat(le);
        }
        if let Some(qn) = se.child_rule("QName") {
            return Ok(self.name_to_pat(&self.qname(qn)));
        }
        Ok(Pat::Wild)
    }

    fn lower_bracketed_pat(&mut self, be: &CstNode) -> Result<Pat, String> {
        let es = be.child_rules("Expr");
        if es.is_empty() {
            return Ok(Pat::Wild);
        }
        if es.len() == 1 {
            return self.lower_pat_node(es[0]);
        }
        let mut ps = Vec::with_capacity(es.len());
        for e in es {
            ps.push(self.lower_pat_node(e)?);
        }
        Ok(self.build_tuple_pat(ps))
    }

    fn lower_list_pat(&mut self, le: &CstNode) -> Result<Pat, String> {
        let es = le.child_rules("Expr");
        let mut cur = Pat::Con {
            ctor: "Nil".to_owned(),
            tag: TAG_NIL,
            args: Vec::new(),
        };
        for e in es.into_iter().rev() {
            let p = self.lower_pat_node(e)?;
            cur = Pat::Con {
                ctor: "Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![p, cur],
            };
        }
        Ok(cur)
    }

    fn name_to_pat(&mut self, raw: &str) -> Pat {
        if raw == "True" {
            return Pat::Bool(true);
        }
        if raw == "False" {
            return Pat::Bool(false);
        }
        if raw == "Nothing" {
            return Pat::Con {
                ctor: "Nothing".to_owned(),
                tag: TAG_NOTHING,
                args: Vec::new(),
            };
        }
        if let Some((cname, tag, _)) = self.lookup_ctor(raw) {
            return Pat::Con {
                ctor: cname,
                tag,
                args: Vec::new(),
            };
        }
        if raw.starts_with(|c: char| c.is_ascii_uppercase()) {
            let tag = self.register_ctor(raw, 0);
            return Pat::Con {
                ctor: raw.to_owned(),
                tag,
                args: Vec::new(),
            };
        }
        Pat::Var(raw.to_owned())
    }

    fn make_ctor_pat(&mut self, raw: &str, args: Vec<Pat>) -> Pat {
        if raw == "Just" {
            return Pat::Con {
                ctor: "Just".to_owned(),
                tag: TAG_JUST,
                args,
            };
        }
        if raw == "Left" {
            return Pat::Con {
                ctor: "Left".to_owned(),
                tag: TAG_LEFT,
                args,
            };
        }
        if raw == "Right" {
            return Pat::Con {
                ctor: "Right".to_owned(),
                tag: TAG_RIGHT,
                args,
            };
        }
        let tag = if let Some((_, t, _)) = self.lookup_ctor(raw) {
            t
        } else {
            self.register_ctor(raw, args.len())
        };
        Pat::Con {
            ctor: raw.to_owned(),
            tag,
            args,
        }
    }

    fn build_tuple_pat(&self, pats: Vec<Pat>) -> Pat {
        match pats.len() {
            0 | 1 => pats.into_iter().next().unwrap_or(Pat::Wild),
            2 => Pat::Con {
                ctor: "_Tuple2".to_owned(),
                tag: TAG_TUPLE2,
                args: pats,
            },
            3 => Pat::Con {
                ctor: "_Tuple3".to_owned(),
                tag: TAG_TUPLE3,
                args: pats,
            },
            _ => {
                let first3: Vec<Pat> = pats[..3].to_vec();
                let tail = self.build_tuple_pat(pats[3..].to_vec());
                let mut all = first3;
                all.push(tail);
                Pat::Con {
                    ctor: "_Tuple4".to_owned(),
                    tag: TAG_TUPLE4,
                    args: all,
                }
            }
        }
    }

    fn build_tuple_expr(&self, exprs: Vec<FrontendExpr>) -> FrontendExpr {
        match exprs.len() {
            0 => unit(),
            1 => exprs.into_iter().next().unwrap(),
            2 => make_con(TAG_TUPLE2, "_Tuple2", exprs),
            3 => make_con(TAG_TUPLE3, "_Tuple3", exprs),
            _ => {
                let mut rest = exprs;
                let right = self.build_tuple_expr(rest.split_off(3));
                rest.push(right);
                make_con(TAG_TUPLE4, "_Tuple4", rest)
            }
        }
    }

    // ---- Closures & Partial Application ----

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
        self.lift_closure_with_caps(params, body, caps)
    }

    fn lift_closure_with_caps(
        &mut self,
        params: Vec<String>,
        body: FrontendExpr,
        caps: Vec<String>,
    ) -> FrontendExpr {
        let sym = self.fresh_name(&format!("_{}__lam", self.mod_name));
        let mut full_params = caps.clone();
        full_params.extend(params);
        self.shared
            .borrow_mut()
            .funcs
            .push(simple_fn(sym.clone(), false, full_params, body));
        FrontendExpr::Closure {
            func: sym,
            captures: caps.into_iter().map(var).collect(),
        }
    }

    fn partial_app(
        &mut self,
        sym: &str,
        applied: Vec<FrontendExpr>,
        caps: Vec<String>,
        rem: usize,
    ) -> FrontendExpr {
        let mut cap_vars = Vec::with_capacity(caps.len() + applied.len());
        for c in &caps {
            cap_vars.push((self.fresh_name("_pc"), var(c)));
        }
        for e in applied {
            cap_vars.push((self.fresh_name("_pa"), e));
        }
        let mut lam_params = Vec::with_capacity(rem);
        for i in 0..rem {
            lam_params.push(self.fresh_name(&format!("_px{i}")));
        }
        let mut args: Vec<FrontendExpr> = cap_vars.iter().map(|(v, _)| var(v)).collect();
        args.extend(lam_params.iter().map(var));
        let body = app(sym, args);
        let cname = self.fresh_name(&format!("_{}__pa", self.mod_name));
        let mut full_params: Vec<String> = cap_vars.iter().map(|(v, _)| v.clone()).collect();
        full_params.extend(lam_params);
        self.shared
            .borrow_mut()
            .funcs
            .push(simple_fn(cname.clone(), false, full_params, body));
        FrontendExpr::Closure {
            func: cname,
            captures: cap_vars.into_iter().map(|(_, e)| e).collect(),
        }
    }

    fn eta_closure(&mut self, sym: &str, caps: Vec<String>, arity: usize) -> FrontendExpr {
        let key = format!("{sym}#{}#{arity}", caps.len());
        if caps.is_empty()
            && let Some(cached) = self.shared.borrow().eta_cache.get(&key).cloned()
        {
            return FrontendExpr::Closure {
                func: cached,
                captures: Vec::new(),
            };
        }
        let cname = self.fresh_name(&format!("_{}__eta", clean_hs_sym(sym)));
        let cap_ps: Vec<String> = (0..caps.len())
            .map(|i| self.fresh_name(&format!("_ec{i}")))
            .collect();
        let arg_ps: Vec<String> = (0..arity)
            .map(|i| self.fresh_name(&format!("_ea{i}")))
            .collect();
        let mut call_args: Vec<FrontendExpr> = cap_ps.iter().map(var).collect();
        call_args.extend(arg_ps.iter().map(var));
        let mut full_params = cap_ps;
        full_params.extend(arg_ps);
        let mut st = self.shared.borrow_mut();
        st.funcs.push(simple_fn(
            cname.clone(),
            false,
            full_params,
            app(sym, call_args),
        ));
        if caps.is_empty() {
            st.eta_cache.insert(key, cname.clone());
        }
        FrontendExpr::Closure {
            func: cname,
            captures: caps.into_iter().map(var).collect(),
        }
    }

    fn ctor_eta(&mut self, cname: &str, tag: u32, arity: usize) -> FrontendExpr {
        let key = format!("ctor#{cname}#{arity}");
        if let Some(cached) = self.shared.borrow().eta_cache.get(&key).cloned() {
            return FrontendExpr::Closure {
                func: cached,
                captures: Vec::new(),
            };
        }
        let fname = self.fresh_name(&format!("_{}__ceta", clean_hs_sym(cname)));
        let arg_ps: Vec<String> = (0..arity)
            .map(|i| self.fresh_name(&format!("_ca{i}")))
            .collect();
        let body = make_con(tag, cname, arg_ps.iter().map(var).collect());
        let mut st = self.shared.borrow_mut();
        st.funcs.push(simple_fn(fname.clone(), false, arg_ps, body));
        st.eta_cache.insert(key, fname.clone());
        FrontendExpr::Closure {
            func: fname,
            captures: Vec::new(),
        }
    }

    // ---- Runtime Helpers ----

    fn ensure_rt_force_list(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__force_list", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = case_expr(
                var("_xs"),
                vec![FrontendAlt {
                    tag: TAG_LCONS,
                    ctor_name: "_LCons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_thk".to_owned()],
                    body: make_con(
                        TAG_CONS,
                        "Cons",
                        vec![var("_h"), call_closure(var("_thk"), vec![int(0)])],
                    ),
                }],
                Some(var("_xs")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_enum_from(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__enum_from", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(&name, vec![prim(PrimOp::Add, vec![var("_n"), int(1)])]),
                vec!["_n".to_owned()],
            );
            let body = make_con(TAG_LCONS, "_LCons", vec![var("_n"), thk]);
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_n".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_enum_to(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__enum_to", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(
                    &name,
                    vec![prim(PrimOp::Add, vec![var("_a"), int(1)]), var("_b")],
                ),
                vec!["_a".to_owned(), "_b".to_owned()],
            );
            let body = if_else(
                prim(PrimOp::Gt, vec![var("_a"), var("_b")]),
                make_con(TAG_NIL, "Nil", Vec::new()),
                make_con(TAG_LCONS, "_LCons", vec![var("_a"), thk]),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_a".to_owned(), "_b".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_list_append(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__list_append", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(&name, vec![var("_t"), var("_ys")]),
                vec!["_t".to_owned(), "_ys".to_owned()],
            );
            let body = case_expr(
                app(fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: make_con(TAG_LCONS, "_LCons", vec![var("_h"), thk]),
                }],
                Some(var("_ys")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned(), "_ys".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_concat_map(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__concat_map", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let tail_thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(&name, vec![var("_f"), var("_t")]),
                vec!["_f".to_owned(), "_t".to_owned()],
            );
            let chain_name = clean_hs_sym(&format!("_rt_{}__cm_chain", self.mod_name));
            let ap_body = case_expr(
                app(&fl, vec![var("_cur")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_ch".to_owned(), "_ct".to_owned()],
                    body: make_con(
                        TAG_LCONS,
                        "_LCons",
                        vec![
                            var("_ch"),
                            self.lift_closure_with_caps(
                                vec!["_thk_u".to_owned()],
                                app(&chain_name, vec![var("_ct"), var("_rest_thk")]),
                                vec!["_ct".to_owned(), "_rest_thk".to_owned()],
                            ),
                        ],
                    ),
                }],
                Some(call_closure(var("_rest_thk"), vec![int(0)])),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                chain_name.clone(),
                false,
                vec!["_cur".to_owned(), "_rest_thk".to_owned()],
                ap_body,
            ));
            let lazy_body = case_expr(
                app(&fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &chain_name,
                        vec![call_closure(var("_f"), vec![var("_h")]), tail_thk],
                    ),
                }],
                Some(make_con(TAG_NIL, "Nil", Vec::new())),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_xs".to_owned()],
                lazy_body,
            ));
        }
        name
    }

    fn ensure_rt_take(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__take", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let body = if_else(
                prim(PrimOp::Le, vec![var("_n"), int(0)]),
                make_con(TAG_NIL, "Nil", Vec::new()),
                case_expr(
                    app(fl, vec![var("_xs")]),
                    vec![FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_CONS,
                            "Cons",
                            vec![
                                var("_h"),
                                app(
                                    &name,
                                    vec![prim(PrimOp::Sub, vec![var("_n"), int(1)]), var("_t")],
                                ),
                            ],
                        ),
                    }],
                    Some(make_con(TAG_NIL, "Nil", Vec::new())),
                ),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_n".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_length(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__length", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let go = clean_hs_sym(&format!("_rt_{}__length_go", self.mod_name));
            let fl = self.ensure_rt_force_list();
            let go_body = case_expr(
                app(fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &go,
                        vec![var("_t"), prim(PrimOp::Add, vec![var("_acc"), int(1)])],
                    ),
                }],
                Some(var("_acc")),
            );
            let mut st = self.shared.borrow_mut();
            st.funcs.push(simple_fn(
                go.clone(),
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                go_body,
            ));
            st.funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                app(&go, vec![var("_xs"), int(0)]),
            ));
        }
        name
    }

    fn ensure_rt_sum(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__sum", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let go = clean_hs_sym(&format!("_rt_{}__sum_go", self.mod_name));
            let fl = self.ensure_rt_force_list();
            let go_body = case_expr(
                app(fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &go,
                        vec![var("_t"), prim(PrimOp::Add, vec![var("_acc"), var("_h")])],
                    ),
                }],
                Some(var("_acc")),
            );
            let mut st = self.shared.borrow_mut();
            st.funcs.push(simple_fn(
                go.clone(),
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                go_body,
            ));
            st.funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                app(&go, vec![var("_xs"), int(0)]),
            ));
        }
        name
    }

    fn ensure_rt_foldl(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__foldl", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let body = case_expr(
                app(fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &name,
                        vec![
                            var("_f"),
                            call_closure(var("_f"), vec![var("_acc"), var("_h")]),
                            var("_t"),
                        ],
                    ),
                }],
                Some(var("_acc")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_acc".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_zip(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__zip", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let body = case_expr(
                app(&fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_xh".to_owned(), "_xt".to_owned()],
                    body: case_expr(
                        app(&fl, vec![var("_ys")]),
                        vec![FrontendAlt {
                            tag: TAG_CONS,
                            ctor_name: "Cons".to_owned(),
                            bindings: vec!["_yh".to_owned(), "_yt".to_owned()],
                            body: make_con(
                                TAG_CONS,
                                "Cons",
                                vec![
                                    make_con(TAG_TUPLE2, "_Tuple2", vec![var("_xh"), var("_yh")]),
                                    app(&name, vec![var("_xt"), var("_yt")]),
                                ],
                            ),
                        }],
                        Some(make_con(TAG_NIL, "Nil", Vec::new())),
                    ),
                }],
                Some(make_con(TAG_NIL, "Nil", Vec::new())),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned(), "_ys".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_rev(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__rev", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = case_expr(
                var("_xs"),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &name,
                        vec![
                            var("_t"),
                            make_con(TAG_CONS, "Cons", vec![var("_h"), var("_acc")]),
                        ],
                    ),
                }],
                Some(var("_acc")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_map_m_state(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__map_m_state", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let rev = self.ensure_rt_rev();
            let body = case_expr(
                app(fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: let_in(
                        "_res",
                        call_closure(call_closure(var("_f"), vec![var("_h")]), vec![var("_st")]),
                        case_expr(
                            var("_res"),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE2,
                                ctor_name: "_Tuple2".to_owned(),
                                bindings: vec!["_v".to_owned(), "_st2".to_owned()],
                                body: app(
                                    &name,
                                    vec![
                                        var("_f"),
                                        var("_t"),
                                        var("_st2"),
                                        make_con(TAG_CONS, "Cons", vec![var("_v"), var("_acc")]),
                                    ],
                                ),
                            }],
                            None,
                        ),
                    ),
                }],
                Some(make_con(
                    TAG_TUPLE2,
                    "_Tuple2",
                    vec![
                        app(rev, vec![var("_acc"), make_con(TAG_NIL, "Nil", Vec::new())]),
                        var("_st"),
                    ],
                )),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec![
                    "_f".to_owned(),
                    "_xs".to_owned(),
                    "_st".to_owned(),
                    "_acc".to_owned(),
                ],
                body,
            ));
        }
        name
    }

    fn ensure_rt_sm_insert(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__sm_insert", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = case_expr(
                var("_m"),
                vec![FrontendAlt {
                    tag: TAG_SM_NODE,
                    ctor_name: "_SMNode".to_owned(),
                    bindings: vec![
                        "_nk".to_owned(),
                        "_nv".to_owned(),
                        "_nl".to_owned(),
                        "_nr".to_owned(),
                    ],
                    body: if_else(
                        prim(PrimOp::Lt, vec![var("_k"), var("_nk")]),
                        make_con(
                            TAG_SM_NODE,
                            "_SMNode",
                            vec![
                                var("_nk"),
                                var("_nv"),
                                app(&name, vec![var("_k"), var("_v"), var("_nl")]),
                                var("_nr"),
                            ],
                        ),
                        if_else(
                            prim(PrimOp::Gt, vec![var("_k"), var("_nk")]),
                            make_con(
                                TAG_SM_NODE,
                                "_SMNode",
                                vec![
                                    var("_nk"),
                                    var("_nv"),
                                    var("_nl"),
                                    app(&name, vec![var("_k"), var("_v"), var("_nr")]),
                                ],
                            ),
                            make_con(
                                TAG_SM_NODE,
                                "_SMNode",
                                vec![var("_k"), var("_v"), var("_nl"), var("_nr")],
                            ),
                        ),
                    ),
                }],
                Some(make_con(
                    TAG_SM_NODE,
                    "_SMNode",
                    vec![
                        var("_k"),
                        var("_v"),
                        make_con(TAG_NOTHING, "Nothing", Vec::new()),
                        make_con(TAG_NOTHING, "Nothing", Vec::new()),
                    ],
                )),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_k".to_owned(), "_v".to_owned(), "_m".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_sm_find_default(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__sm_find", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = case_expr(
                var("_m"),
                vec![FrontendAlt {
                    tag: TAG_SM_NODE,
                    ctor_name: "_SMNode".to_owned(),
                    bindings: vec![
                        "_nk".to_owned(),
                        "_nv".to_owned(),
                        "_nl".to_owned(),
                        "_nr".to_owned(),
                    ],
                    body: if_else(
                        prim(PrimOp::Lt, vec![var("_k"), var("_nk")]),
                        app(&name, vec![var("_def"), var("_k"), var("_nl")]),
                        if_else(
                            prim(PrimOp::Gt, vec![var("_k"), var("_nk")]),
                            app(&name, vec![var("_def"), var("_k"), var("_nr")]),
                            var("_nv"),
                        ),
                    ),
                }],
                Some(var("_def")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_def".to_owned(), "_k".to_owned(), "_m".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_set_from_list(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__set_from_list", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let fl = self.ensure_rt_force_list();
            let ins = self.ensure_rt_sm_insert();
            let body = case_expr(
                app(fl, vec![var("_xs")]),
                vec![FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["_h".to_owned(), "_t".to_owned()],
                    body: app(
                        &name,
                        vec![var("_t"), app(ins, vec![var("_h"), int(0), var("_acc")])],
                    ),
                }],
                Some(var("_acc")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_set_foldl(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__set_foldl", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = case_expr(
                var("_s"),
                vec![FrontendAlt {
                    tag: TAG_SM_NODE,
                    ctor_name: "_SMNode".to_owned(),
                    bindings: vec![
                        "_k".to_owned(),
                        "_v".to_owned(),
                        "_l".to_owned(),
                        "_r".to_owned(),
                    ],
                    body: {
                        let a1 = app(&name, vec![var("_f"), var("_acc"), var("_l")]);
                        let a2 = call_closure(var("_f"), vec![a1, var("_k")]);
                        app(&name, vec![var("_f"), a2, var("_r")])
                    },
                }],
                Some(var("_acc")),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_acc".to_owned(), "_s".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_unpack(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__unpack", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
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
                            &name,
                            vec![var("_s"), prim(PrimOp::Add, vec![var("_i"), int(1)])],
                        ),
                    ],
                ),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_s".to_owned(), "_i".to_owned()],
                body,
            ));
        }
        name
    }

    fn lower_hs_builtin_value(
        &mut self,
        raw: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Option<TypedExpr> {
        let base = self.builtin_name(raw);
        let raw = base.as_str();
        match raw {
            "+" | "-" | "*" | "/" | "==" | "/=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | ":"
            | "++" | "!!" | "." | "$" | "mod" | "div" | "quot" | "rem" | ".&." | ".|." | "xor"
            | "shiftL" | "shiftR" => {
                let a = self.fresh_name("_oa");
                let b = self.fresh_name("_ob");
                let body = self
                    .combine_hs_op(
                        TypedExpr::scalar(var(&a)),
                        raw,
                        TypedExpr::scalar(var(&b)),
                        env,
                    )
                    .expr;
                Some(TypedExpr::scalar(self.lift_closure(
                    vec![a, b],
                    body,
                    &BTreeSet::new(),
                )))
            }
            "id" | "not" | "negate" | "abs" | "show" | "even" | "odd" | "fst" | "snd" | "head"
            | "tail" | "null" | "length" | "reverse" | "repeat" => {
                let a = self.fresh_name("_ba");
                let body = self
                    .lower_hs_call(raw, vec![TypedExpr::scalar(var(&a))], env, &BTreeSet::new())
                    .expr;
                Some(TypedExpr::scalar(self.lift_closure(
                    vec![a],
                    body,
                    &BTreeSet::new(),
                )))
            }
            "const" | "take" | "drop" | "map" | "filter" | "iterate" => {
                let a = self.fresh_name("_ba");
                let b = self.fresh_name("_bb");
                let body = self
                    .lower_hs_call(
                        raw,
                        vec![TypedExpr::scalar(var(&a)), TypedExpr::scalar(var(&b))],
                        env,
                        &BTreeSet::new(),
                    )
                    .expr;
                Some(TypedExpr::scalar(self.lift_closure(
                    vec![a, b],
                    body,
                    &BTreeSet::new(),
                )))
            }
            "zipWith" | "foldl" | "foldl'" | "foldr" => {
                let a = self.fresh_name("_ba");
                let b = self.fresh_name("_bb");
                let c = self.fresh_name("_bc");
                let body = self
                    .lower_hs_call(
                        raw,
                        vec![
                            TypedExpr::scalar(var(&a)),
                            TypedExpr::scalar(var(&b)),
                            TypedExpr::scalar(var(&c)),
                        ],
                        env,
                        &BTreeSet::new(),
                    )
                    .expr;
                Some(TypedExpr::scalar(self.lift_closure(
                    vec![a, b, c],
                    body,
                    &BTreeSet::new(),
                )))
            }
            _ => None,
        }
    }

    fn match_hs_list(
        &mut self,
        scrut: FrontendExpr,
        h_name: &str,
        mut on_cell: impl FnMut(&mut Self, FrontendExpr) -> FrontendExpr,
        on_nil: FrontendExpr,
    ) -> FrontendExpr {
        let cons_body = on_cell(self, var("_t"));
        let lcons_body = on_cell(self, call_closure(var("_thk"), vec![int(0)]));
        case_expr(
            scrut,
            vec![
                FrontendAlt {
                    tag: TAG_CONS,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec![h_name.to_owned(), "_t".to_owned()],
                    body: cons_body,
                },
                FrontendAlt {
                    tag: TAG_LCONS,
                    ctor_name: "_LCons".to_owned(),
                    bindings: vec![h_name.to_owned(), "_thk".to_owned()],
                    body: lcons_body,
                },
            ],
            Some(on_nil),
        )
    }

    fn ensure_rt_force_list_n(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__force_list_n", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = if_else(
                prim(PrimOp::Le, vec![var("_n"), int(0)]),
                var("_xs"),
                self.match_hs_list(
                    var("_xs"),
                    "_h",
                    |_, tail| {
                        make_con(
                            TAG_CONS,
                            "Cons",
                            vec![
                                var("_h"),
                                app(
                                    &name,
                                    vec![tail, prim(PrimOp::Sub, vec![var("_n"), int(1)])],
                                ),
                            ],
                        )
                    },
                    var("_xs"),
                ),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned(), "_n".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_list_index(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__list_index", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = self.match_hs_list(
                var("_xs"),
                "_h",
                |_, tail| {
                    if_else(
                        prim(PrimOp::Le, vec![var("_i"), int(0)]),
                        var("_h"),
                        app(
                            &name,
                            vec![tail, prim(PrimOp::Sub, vec![var("_i"), int(1)])],
                        ),
                    )
                },
                int(0),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned(), "_i".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_drop(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__drop", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = if_else(
                prim(PrimOp::Le, vec![var("_n"), int(0)]),
                var("_xs"),
                self.match_hs_list(
                    var("_xs"),
                    "_h",
                    |_, tail| {
                        app(
                            &name,
                            vec![prim(PrimOp::Sub, vec![var("_n"), int(1)]), tail],
                        )
                    },
                    make_con(TAG_NIL, "Nil", Vec::new()),
                ),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_n".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_head(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__head", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = self.match_hs_list(var("_xs"), "_h", |_, _| var("_h"), int(0));
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_tail(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__tail", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = self.match_hs_list(
                var("_xs"),
                "_h",
                |_, tail| tail,
                make_con(TAG_NIL, "Nil", Vec::new()),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_null(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__null", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = self.match_hs_list(var("_xs"), "_h", |_, _| bool_lit(false), bool_lit(true));
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_zip_with(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__zip_with", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let step = clean_hs_sym(&format!("_rt_{}__zip_with_step", self.mod_name));
            let step_body = case_expr(
                var("_ys"),
                vec![
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_hy".to_owned(), "_ty".to_owned()],
                        body: make_con(
                            TAG_LCONS,
                            "_LCons",
                            vec![
                                call_closure(var("_f"), vec![var("_hx"), var("_hy")]),
                                self.lift_closure_with_caps(
                                    vec!["_thk_u".to_owned()],
                                    app(
                                        &name,
                                        vec![
                                            var("_f"),
                                            call_closure(var("_thkx"), vec![int(0)]),
                                            var("_ty"),
                                        ],
                                    ),
                                    vec!["_f".to_owned(), "_thkx".to_owned(), "_ty".to_owned()],
                                ),
                            ],
                        ),
                    },
                    FrontendAlt {
                        tag: TAG_LCONS,
                        ctor_name: "_LCons".to_owned(),
                        bindings: vec!["_hy".to_owned(), "_thky".to_owned()],
                        body: make_con(
                            TAG_LCONS,
                            "_LCons",
                            vec![
                                call_closure(var("_f"), vec![var("_hx"), var("_hy")]),
                                self.lift_closure_with_caps(
                                    vec!["_thk_u".to_owned()],
                                    app(
                                        &name,
                                        vec![
                                            var("_f"),
                                            call_closure(var("_thkx"), vec![int(0)]),
                                            call_closure(var("_thky"), vec![int(0)]),
                                        ],
                                    ),
                                    vec!["_f".to_owned(), "_thkx".to_owned(), "_thky".to_owned()],
                                ),
                            ],
                        ),
                    },
                ],
                Some(make_con(TAG_NIL, "Nil", Vec::new())),
            );
            let xs_body = case_expr(
                var("_xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_hx".to_owned(), "_tx".to_owned()],
                        body: app(
                            &step,
                            vec![
                                var("_f"),
                                var("_hx"),
                                self.lift_closure_with_caps(
                                    vec!["_thk_u".to_owned()],
                                    var("_tx"),
                                    vec!["_tx".to_owned()],
                                ),
                                var("_ys"),
                            ],
                        ),
                    },
                    FrontendAlt {
                        tag: TAG_LCONS,
                        ctor_name: "_LCons".to_owned(),
                        bindings: vec!["_hx".to_owned(), "_thkx".to_owned()],
                        body: app(&step, vec![var("_f"), var("_hx"), var("_thkx"), var("_ys")]),
                    },
                ],
                Some(make_con(TAG_NIL, "Nil", Vec::new())),
            );
            let mut st = self.shared.borrow_mut();
            st.funcs.push(simple_fn(
                step,
                false,
                vec![
                    "_f".to_owned(),
                    "_hx".to_owned(),
                    "_thkx".to_owned(),
                    "_ys".to_owned(),
                ],
                step_body,
            ));
            st.funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_xs".to_owned(), "_ys".to_owned()],
                xs_body,
            ));
        }
        name
    }

    fn ensure_rt_map(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__map", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let cons_thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(&name, vec![var("_f"), var("_t")]),
                vec!["_f".to_owned(), "_t".to_owned()],
            );
            let lcons_thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(
                    &name,
                    vec![var("_f"), call_closure(var("_thk"), vec![int(0)])],
                ),
                vec!["_f".to_owned(), "_thk".to_owned()],
            );
            let body = case_expr(
                var("_xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: make_con(
                            TAG_LCONS,
                            "_LCons",
                            vec![call_closure(var("_f"), vec![var("_h")]), cons_thk],
                        ),
                    },
                    FrontendAlt {
                        tag: TAG_LCONS,
                        ctor_name: "_LCons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_thk".to_owned()],
                        body: make_con(
                            TAG_LCONS,
                            "_LCons",
                            vec![call_closure(var("_f"), vec![var("_h")]), lcons_thk],
                        ),
                    },
                ],
                Some(make_con(TAG_NIL, "Nil", Vec::new())),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_filter(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__filter", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let cons_thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(&name, vec![var("_p"), var("_t")]),
                vec!["_p".to_owned(), "_t".to_owned()],
            );
            let lcons_thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(
                    &name,
                    vec![var("_p"), call_closure(var("_thk"), vec![int(0)])],
                ),
                vec!["_p".to_owned(), "_thk".to_owned()],
            );
            let body = case_expr(
                var("_xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_t".to_owned()],
                        body: if_else(
                            call_closure(var("_p"), vec![var("_h")]),
                            make_con(TAG_LCONS, "_LCons", vec![var("_h"), cons_thk]),
                            app(&name, vec![var("_p"), var("_t")]),
                        ),
                    },
                    FrontendAlt {
                        tag: TAG_LCONS,
                        ctor_name: "_LCons".to_owned(),
                        bindings: vec!["_h".to_owned(), "_thk".to_owned()],
                        body: if_else(
                            call_closure(var("_p"), vec![var("_h")]),
                            make_con(TAG_LCONS, "_LCons", vec![var("_h"), lcons_thk]),
                            app(
                                &name,
                                vec![var("_p"), call_closure(var("_thk"), vec![int(0)])],
                            ),
                        ),
                    },
                ],
                Some(make_con(TAG_NIL, "Nil", Vec::new())),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_p".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_foldr(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__foldr", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let body = self.match_hs_list(
                var("_xs"),
                "_h",
                |_, tail| {
                    call_closure(
                        var("_f"),
                        vec![var("_h"), app(&name, vec![var("_f"), var("_z"), tail])],
                    )
                },
                var("_z"),
            );
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_z".to_owned(), "_xs".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_reverse(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__reverse", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let go = clean_hs_sym(&format!("_rt_{}__rev_go", self.mod_name));
            let go_body = self.match_hs_list(
                var("_xs"),
                "_h",
                |_, tail| {
                    app(
                        &go,
                        vec![
                            tail,
                            make_con(TAG_CONS, "Cons", vec![var("_h"), var("_acc")]),
                        ],
                    )
                },
                var("_acc"),
            );
            let mut st = self.shared.borrow_mut();
            st.funcs.push(simple_fn(
                go.clone(),
                false,
                vec!["_xs".to_owned(), "_acc".to_owned()],
                go_body,
            ));
            st.funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_xs".to_owned()],
                app(&go, vec![var("_xs"), make_con(TAG_NIL, "Nil", Vec::new())]),
            ));
        }
        name
    }

    fn ensure_rt_repeat(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__repeat", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(&name, vec![var("_x")]),
                vec!["_x".to_owned()],
            );
            let body = make_con(TAG_LCONS, "_LCons", vec![var("_x"), thk]);
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_x".to_owned()],
                body,
            ));
        }
        name
    }

    fn ensure_rt_iterate(&mut self) -> String {
        let name = clean_hs_sym(&format!("_rt_{}__iterate", self.mod_name));
        let inserted = self.shared.borrow_mut().rt_emitted.insert(name.clone());
        if inserted {
            let thk = self.lift_closure_with_caps(
                vec!["_thk_u".to_owned()],
                app(
                    &name,
                    vec![var("_f"), call_closure(var("_f"), vec![var("_x")])],
                ),
                vec!["_f".to_owned(), "_x".to_owned()],
            );
            let body = make_con(TAG_LCONS, "_LCons", vec![var("_x"), thk]);
            self.shared.borrow_mut().funcs.push(simple_fn(
                name.clone(),
                false,
                vec!["_f".to_owned(), "_x".to_owned()],
                body,
            ));
        }
        name
    }
}

pub(crate) fn clean_hs_sym(s: &str) -> String {
    let trimmed = s.trim();
    let mut out = String::with_capacity(trimmed.len() + 4);
    for ch in trimmed.chars() {
        match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => out.push(ch),
            '\'' => out.push_str("_p"),
            '.' => out.push_str("__"),
            '<' => out.push_str("_lt"),
            '>' => out.push_str("_gt"),
            '=' => out.push_str("_eq"),
            '*' => out.push_str("_st"),
            '+' => out.push_str("_pl"),
            '-' => out.push_str("_mn"),
            '/' => out.push_str("_dv"),
            '$' => out.push_str("_dl"),
            ':' => out.push_str("_cl"),
            '|' => out.push_str("_br"),
            '!' => out.push_str("_ex"),
            '&' => out.push_str("_am"),
            _ => out.push('_'),
        }
    }
    if out.is_empty() {
        "_hs".to_owned()
    } else {
        out
    }
}

/// Names that `import`s of user modules (not the standard library) bring into scope.
#[derive(Debug, Clone, Default)]
struct UserImports {
    /// Some user module is imported unqualified without an import list (or with `hiding`).
    open: bool,
    /// Names listed in unqualified import lists of user modules.
    names: BTreeSet<String>,
    /// Module names and `as` aliases of user modules, for qualified names.
    qualifiers: BTreeSet<String>,
}

impl UserImports {
    fn collect(top_decls: &[&CstNode]) -> Self {
        top_decls
            .iter()
            .filter_map(|td| td.child_rule("ImportDecl"))
            .fold(Self::default(), |acc, imp| acc.with_import(imp))
    }

    fn with_import(mut self, imp: &CstNode) -> Self {
        let mods: Vec<String> = imp
            .child_rules("ModId")
            .iter()
            .map(|m| m.collect_text().trim().to_owned())
            .collect();
        let Some(module) = mods.first().filter(|m| !is_library_module(m)) else {
            return self;
        };
        self.qualifiers
            .insert(mods.get(1).unwrap_or(module).clone());
        if imp.has_token("qualified") {
            return self;
        }
        match imp.child_rule("ImportSpec") {
            Some(spec) if !spec.has_token("hiding") => {
                self.names
                    .extend(spec.child_rules("ImportItem").iter().filter_map(|it| {
                        it.child_rule("Name")
                            .map(|n| strip_parens(&n.collect_text()))
                    }));
            }
            _ => self.open = true,
        }
        self
    }

    /// The unqualified name to call if `raw` comes from a user module import.
    fn resolve(&self, raw: &str) -> Option<String> {
        match split_qualified(raw) {
            Some((q, base)) => self.qualifiers.contains(q).then(|| base.to_owned()),
            None => (self.open || self.names.contains(raw)).then(|| raw.to_owned()),
        }
    }
}

/// A builtin applied to an argument shape that its lowering would turn into a wrong value.
/// Only shapes the untyped lowering can see (string and floating-point values) are caught.
fn unsupported_builtin_arg(raw: &str, args: &[TypedExpr]) -> Option<String> {
    let list_positions: &[usize] = match raw {
        "length" | "sum" | "head" | "tail" | "null" | "reverse" => &[0],
        "take" | "drop" | "map" | "filter" => &[1],
        "foldr" | "foldl" | "foldl'" => &[2],
        "zip" => &[0, 1],
        "zipWith" => &[1, 2],
        _ => &[],
    };
    let shown: &[usize] = match raw {
        "show" | "print" => &[0],
        _ => &[],
    };
    let shape = |a: &TypedExpr| {
        if a.is_str {
            Some("String")
        } else if a.is_float {
            Some("Double")
        } else {
            None
        }
    };
    list_positions
        .iter()
        .chain(shown)
        .filter_map(|&i| args.get(i).and_then(shape))
        .next()
        .map(|what| format!("unsupported argument for '{raw}': {what} (ADR 0049)"))
}

/// Modules that `mimoid-hs` provides through builtin name matching, not through user sources.
fn is_library_module(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "Data.", "Control.", "System.", "GHC.", "Text.", "Unsafe.", "Debug.", "Foreign.",
    ];
    name == "Prelude" || name == "Numeric" || PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Split `M.f` or `Data.Map.lookup` into the qualifier and the base name.
/// Operators such as `.` and `.&.` are not qualified names.
fn split_qualified(raw: &str) -> Option<(&str, &str)> {
    let is_conid = |seg: &str| {
        seg.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'')
    };
    raw.char_indices()
        .filter(|&(_, c)| c == '.')
        .map(|(i, _)| (&raw[..i], &raw[i + 1..]))
        .rfind(|(q, base)| !base.is_empty() && q.split('.').all(is_conid))
}

/// The unqualified part of a possibly qualified name.
fn base_name(raw: &str) -> &str {
    split_qualified(raw).map_or(raw, |(_, b)| b)
}

fn is_ctor_name(raw: &str) -> bool {
    base_name(raw).starts_with(|c: char| c.is_ascii_uppercase())
}

fn strip_parens(text: &str) -> String {
    let t = text.trim();
    t.strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .map_or(t, str::trim)
        .to_owned()
}

/// ADR 0049 I4: names starting with `prim'` are reserved for the base library.
fn check_reserved_names(blk: &CstNode) -> Result<(), String> {
    let names_in = |nodes: Vec<&CstNode>| -> Vec<String> {
        nodes
            .into_iter()
            .flat_map(|n| n.find_all("QName"))
            .map(clean_hs_name)
            .collect()
    };
    let sig_names = nested_rules(blk, "TypeSig")
        .into_iter()
        .flat_map(|ts| ts.child_rules("VarName"))
        .map(clean_hs_name);
    let lhs = nested_rules(blk, "FunBind")
        .into_iter()
        .filter_map(|fb| fb.child_rule("FunBindAt")?.child_rule("LhsExpr"))
        .collect();
    let binds = nested_rules(blk, "PatBindStmt")
        .into_iter()
        .filter_map(|pb| pb.child_rule("Expr"))
        .collect();
    sig_names
        .chain(names_in(lhs))
        .chain(names_in(nested_rules(blk, "LamPat")))
        .chain(names_in(binds))
        .find(|n| base_name(n).starts_with("prim'"))
        .map_or(Ok(()), |n| {
            Err(format!(
                "reserved name '{n}': names starting with prim' are reserved for the base library"
            ))
        })
}

/// All descendant rules of `kind`, including ones nested inside a match.
fn nested_rules<'a>(node: &'a CstNode, kind: &str) -> Vec<&'a CstNode> {
    let own = (!node.is_token && node.kind == kind).then_some(node);
    own.into_iter()
        .chain(node.children.iter().flat_map(|c| nested_rules(c, kind)))
        .collect()
}

fn clean_hs_name(qn: &CstNode) -> String {
    let raw = qn.collect_text().trim().to_owned();
    if let Some(inner) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return inner.trim().to_owned();
    }
    raw
}

/// A runtime error, raised as an `ErrorCall` exception.
fn hs_error(msg: &str) -> FrontendExpr {
    throw_expr(make_con(TAG_ERROR_CALL, "ErrorCall", vec![str_lit(msg)]))
}

/// Modules whose qualified names the lowering matches literally (`S.foldl'`), so their
/// qualifiers are kept.
const LITERAL_QUALIFIED_MODULES: &[&str] = &["Data.Map", "Data.Map.Strict", "Data.Set"];

/// The qualifiers an import brings into scope: the module name and its `as` name.
fn import_qualifiers(imp: &CstNode) -> Vec<String> {
    let ids: Vec<String> = imp
        .child_rules("ModId")
        .iter()
        .map(|m| m.collect_text().trim().to_owned())
        .collect();
    match ids.first() {
        Some(module) if !LITERAL_QUALIFIED_MODULES.contains(&module.as_str()) => ids,
        _ => Vec::new(),
    }
}

/// Splits `M.N.name` (or `M.N.op`) into `("M.N", "name")`; `None` for an unqualified name.
fn split_qual(raw: &str) -> Option<(&str, &str)> {
    fn qual_end(raw: &str, start: usize) -> usize {
        let rest = &raw[start..];
        let seg = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '\''))
            .unwrap_or(rest.len());
        let is_qual_seg = seg > 0
            && rest.starts_with(|c: char| c.is_ascii_uppercase())
            && rest[seg..].starts_with('.')
            && seg + 1 < rest.len();
        if is_qual_seg {
            qual_end(raw, start + seg + 1)
        } else {
            start
        }
    }
    match qual_end(raw, 0) {
        0 => None,
        end => Some((&raw[..end - 1], &raw[end..])),
    }
}

/// The variables a pattern binds, left to right.
fn pat_vars(p: &Pat) -> Vec<String> {
    match p {
        Pat::Var(v) => vec![v.clone()],
        Pat::As(v, inner) => std::iter::once(v.clone()).chain(pat_vars(inner)).collect(),
        Pat::Con { args, .. } => args.iter().flat_map(pat_vars).collect(),
        Pat::Or(l, _) => pat_vars(l),
        Pat::Wild | Pat::Int(_) | Pat::Bool(_) | Pat::Str(_) => Vec::new(),
    }
}

fn pat_list_depth(p: &Pat) -> usize {
    match p {
        Pat::Con { tag, args, .. } => {
            if *tag == TAG_NIL {
                1
            } else if *tag == TAG_CONS {
                let tail_d = args.get(1).map_or(0, pat_list_depth);
                1 + tail_d
            } else {
                args.iter().map(pat_list_depth).max().unwrap_or(0)
            }
        }
        Pat::As(_, inner) => pat_list_depth(inner),
        Pat::Or(l, r) => pat_list_depth(l).max(pat_list_depth(r)),
        _ => 0,
    }
}

fn hs_promote_lit(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        match e {
            FrontendExpr::IntLit(n) => float_lit(n as f64),
            other => other,
        }
    } else {
        e
    }
}

fn funbind_head_and_arity(fb: &CstNode) -> Option<(String, usize)> {
    let fba = fb.child_rule("FunBindAt")?;
    let lhs = fba.child_rule("LhsExpr")?;
    let aes = lhs.child_rules("AppExpr");
    let ops = lhs.child_rules("InfixOp");
    if !ops.is_empty() && aes.len() >= 2 {
        return Some((ops[0].collect_text().trim().to_owned(), 2));
    }
    let ae = aes.first()?;
    let ses = ae.child_rules("SimpleExpr");
    let first = ses.first()?;
    let head = first.child_rule("QName").map(clean_hs_name)?;
    Some((head, ses.len().saturating_sub(1)))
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
    let txt = t.collect_text();
    let parts = split_top_level_arrows(&txt);
    let mut param_is_float = Vec::new();
    let mut param_is_string = Vec::new();
    if parts.len() > 1 {
        for p in &parts[..parts.len() - 1] {
            param_is_float.push(p.trim() == "Double");
            param_is_string.push(p.trim() == "String");
        }
    }
    let ret = parts.last().copied().unwrap_or("").trim();
    FnSig {
        param_is_float,
        param_is_string,
        ret_is_float: ret == "Double",
        ret_is_state: ret.starts_with("State"),
        ret_is_parser: ret.starts_with("Parser"),
    }
}

fn lower_hs_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    if let Some(f) = lit.child_rule("FloatLit") {
        let v: f64 = f
            .collect_text()
            .trim()
            .parse()
            .map_err(|e| format!("{e}"))?;
        return Ok(TypedExpr::float(float_lit(v)));
    }
    if let Some(i) = lit.child_rule("IntLit") {
        let s = i.collect_text().trim().to_owned();
        let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            i64::from_str_radix(h, 16).unwrap_or(0)
        } else if let Some(o) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
            i64::from_str_radix(o, 8).unwrap_or(0)
        } else {
            s.parse::<i64>().unwrap_or(0)
        };
        return Ok(TypedExpr::scalar(int(v)));
    }
    if let Some(c) = lit.child_rule("CharLit") {
        return Ok(TypedExpr::scalar(int(parse_hs_char(
            c.collect_text().trim(),
        ))));
    }
    if let Some(s) = lit.child_rule("StrLit") {
        let raw = s
            .collect_text()
            .trim()
            .strip_prefix('"')
            .and_then(|x| x.strip_suffix('"'))
            .unwrap_or("")
            .to_owned();
        return Ok(TypedExpr::text(str_lit(unescape_string(&raw))));
    }
    Ok(TypedExpr::scalar(unit()))
}

fn literal_to_pat(lit: &CstNode) -> Result<Pat, String> {
    let t = lower_hs_literal(lit)?;
    Ok(match &t.expr {
        FrontendExpr::IntLit(n) => Pat::Int(*n),
        FrontendExpr::BoolLit(b) => Pat::Bool(*b),
        FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
        _ => Pat::Wild,
    })
}

fn parse_hs_char(raw: &str) -> i64 {
    let inner = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(" ");
    unescape_string(inner)
        .chars()
        .next()
        .map_or(0, |ch| ch as i64)
}
