//! CST -> `FrontendCoreModule` lowering for OCaml 5 via `libpeghs` (`OCaml.hpeg`).

use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, HandlerKind,
    PrimOp,
};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, float_lit, handle_expr,
    if_else, int, let_in, make_con, make_mimoid_entry, make_module, perform, prim, resume_expr,
    rt_putstr, simple_fn, str_lit, throw_expr, try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{ModuleInterface, NameEnv};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unsupported_declaration};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

const OCAML_GRAMMAR: &str = include_str!("../grammar/OCaml.hpeg");
const OCAML_TRIVIA: &[&str] = &["Ws", "Comment", "LineDirective", "Shebang"];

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
    let loaded = PeghsGrammar::load(OCAML_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache OCaml grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, OCAML_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The OCaml frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse,
    collect_interface,
    compile_source,
    dump_cst,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, OCAML_TRIVIA)?.cst)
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
    let mod_name = module_name_from_path(path);
    let mut ctx = LowerCtx::new(mod_name);
    ctx.lower_implementation(cst, is_entry)?;
    Ok(make_module("ocaml", ctx.ctors, ctx.funcs))
}

fn module_name_from_path(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Main");
    let mut chars = stem.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "Main".to_owned(),
    }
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
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
        }
    }
}

#[derive(Debug, Clone)]
struct RecordDef {
    ctor: String,
    tag: u32,
    fields: Vec<String>,
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    records: Vec<RecordDef>,
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    fn_ret_float: BTreeMap<String, bool>,
    mod_name: String,
    module_fns: BTreeMap<String, usize>,
    eta_cache: BTreeMap<String, String>,
    entry_target: Option<String>,
}

impl LowerCtx {
    fn new(mod_name: String) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("_Cons", TAG_CONS, 2);
        ctors.register_fixed("None", TAG_NONE, 0);
        ctors.register_fixed("Some", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);

        let mut known_ctors = BTreeMap::new();
        known_ctors.insert("None".to_owned(), ("None".to_owned(), TAG_NONE, 0));
        known_ctors.insert("Some".to_owned(), ("Some".to_owned(), TAG_SOME, 1));

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::default(),
            known_ctors,
            records: Vec::new(),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            mod_name,
            module_fns: BTreeMap::new(),
            eta_cache: BTreeMap::new(),
            entry_target: None,
        }
    }

    fn lower_implementation(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        let Some(st) = root.child_rule("Structure") else {
            return Ok(());
        };
        let mut items = Vec::new();
        for se in st.child_rules("StructureElement") {
            if let Some(si) = se.child_rule("StructureItem") {
                items.push(si);
            }
        }
        // Pass 1: register types, exceptions, extensions, and top-level let names.
        for si in &items {
            if let Some(lsi) = si.child_rule("LocalStructureItem") {
                self.register_local_structure_item(lsi);
            } else if let Some(lb) = si.child_rule("LetBindings")
                && let Some(lbn) = lb.child_rule("LetBindingsNoExt")
            {
                for (name, arity) in collect_let_binding_arities(lbn) {
                    self.module_fns.insert(name, arity);
                }
            }
        }
        // Pass 2: lower top-level let bindings; report any other declaration that
        // produces code as unsupported, in source order (ADR 0051).
        for ch in st.children.iter().filter(|c| !c.is_token) {
            match ch.kind.as_str() {
                "StructureElement" => {
                    if let Some(e) = ch.child_rule("StrExp") {
                        return Err(unsupported_declaration(e));
                    }
                    if let Some(si) = ch.child_rule("StructureItem") {
                        self.lower_structure_item(si, is_entry)?;
                    }
                }
                _ => return Err(unsupported_declaration(ch)),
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

    /// Classify one `StructureItem` (ADR 0051).
    /// Lowered: `let` without an extension. No-code: `open`, `type` (also `+=`), `exception`,
    /// `val`, `module type`, `class type`, floating attributes.
    /// Everything else is an unsupported declaration.
    fn lower_structure_item(&mut self, si: &CstNode, is_entry: bool) -> Result<(), String> {
        let Some(item) = si.children.iter().find(|c| !c.is_token) else {
            return Ok(());
        };
        match item.kind.as_str() {
            "LetBindings" => match item.child_rule("LetBindingsNoExt") {
                Some(lbn) => self.lower_top_let_bindings(lbn, is_entry),
                None => Err(unsupported_declaration(item)),
            },
            "LocalStructureItem" => {
                let Some(decl) = item.children.iter().find(|c| !c.is_token) else {
                    return Ok(());
                };
                match decl.kind.as_str() {
                    "OpenDecl" | "TypeDecls" | "StrTypeExtension" | "StrExceptionDecl"
                    | "SigExceptionDecl" | "ValueDescription" | "ModuleTypeDecl"
                    | "ClassTypeDecls" | "FloatingAttribute" => Ok(()),
                    _ => Err(unsupported_declaration(decl)),
                }
            }
            _ => Err(unsupported_declaration(item)),
        }
    }

    fn register_local_structure_item(&mut self, lsi: &CstNode) {
        if let Some(td) = lsi.child_rule("TypeDecls") {
            self.register_type_decls(td);
        }
        if let Some(ste) = lsi.child_rule("StrTypeExtension") {
            for ec in ste.find_all("ExtConstructor") {
                if let Some(cd) = ec.child_rule("ConstructorDecl") {
                    self.register_constructor_decl(cd);
                }
            }
        }
        if let Some(sed) = lsi.child_rule("SigExceptionDecl")
            && let Some(ci) = sed.child_rule("ConstrIdent")
        {
            let cname = ci.collect_text().trim().to_owned();
            let arity = sed
                .child_rule("GeneralizedArgs")
                .and_then(|ga| ga.child_rule("ConstructorArguments"))
                .map(|ca| ca.child_rules("AtomicType").len())
                .unwrap_or(0);
            let tag = self.ctors.get_or_register(&cname, arity);
            self.known_ctors.insert(cname.clone(), (cname, tag, arity));
        }
        if let Some(sed) = lsi.child_rule("StrExceptionDecl")
            && let Some(ci) = sed.child_rule("ConstrIdent")
        {
            let cname = ci.collect_text().trim().to_owned();
            let tag = self.ctors.get_or_register(&cname, 1);
            self.known_ctors.insert(cname.clone(), (cname, tag, 1));
        }
        if let Some(mb) = lsi.child_rule("ModuleBinding") {
            for inner_lsi in mb.find_all("LocalStructureItem") {
                self.register_local_structure_item(inner_lsi);
            }
        }
    }

    fn register_type_decls(&mut self, td: &CstNode) {
        // First TypeDecl in TypeDecls
        let tname = td
            .child_rule("Lid")
            .map(|l| l.collect_text().trim().to_owned())
            .unwrap_or_else(|| "rec".to_owned());
        if let Some(tk) = td.child_rule("TypeKind")
            && let Some(netk) = tk.child_rule("NonEmptyTypeKind")
        {
            self.register_non_empty_type_kind(&tname, netk);
        }
        for atd in td.child_rules("AndTypeDecl") {
            let nm = atd
                .child_rule("Lid")
                .map(|l| l.collect_text().trim().to_owned())
                .unwrap_or_else(|| "rec".to_owned());
            if let Some(tk) = atd.child_rule("TypeKind")
                && let Some(netk) = tk.child_rule("NonEmptyTypeKind")
            {
                self.register_non_empty_type_kind(&nm, netk);
            }
        }
    }

    fn register_non_empty_type_kind(&mut self, tname: &str, netk: &CstNode) {
        if let Some(cds) = netk.child_rule("ConstructorDecls") {
            for cd in cds.child_rules("ConstructorDecl") {
                self.register_constructor_decl(cd);
            }
        } else if let Some(lds) = netk.child_rule("LabelDecls") {
            let mut fields = Vec::new();
            for ld in lds.child_rules("LabelDecl") {
                if let Some(lid) = ld.child_rule("Lid") {
                    fields.push(lid.collect_text().trim().to_owned());
                }
            }
            let arity = fields.len();
            let ctor_nm = format!("_Rec_{tname}");
            let tag = self.ctors.get_or_register(&ctor_nm, arity);
            for (idx, fnm) in fields.iter().enumerate() {
                self.field_accessors.entry(fnm.clone()).or_default().push((
                    ctor_nm.clone(),
                    tag,
                    arity,
                    idx,
                ));
            }
            self.records.push(RecordDef {
                ctor: ctor_nm,
                tag,
                fields,
            });
        }
    }

    fn register_constructor_decl(&mut self, cd: &CstNode) {
        let Some(ci) = cd.child_rule("ConstrIdent") else {
            return;
        };
        let cname = ci.collect_text().trim().to_owned();
        let arity = if let Some(ga) = cd.child_rule("GeneralizedArgs") {
            if let Some(ca) = ga.child_rule("ConstructorArguments") {
                ca.child_rules("AtomicType").len().max(1)
            } else {
                ga.child_rules("AtomicType").len()
            }
        } else {
            0
        };
        let tag = self.ctors.get_or_register(&cname, arity);
        self.known_ctors.insert(cname.clone(), (cname, tag, arity));
    }

    fn lower_top_let_bindings(&mut self, lbn: &CstNode, is_entry: bool) -> Result<(), String> {
        let mut bodies = Vec::new();
        if let Some(b) = lbn.child_rule("LetBindingBody") {
            bodies.push(b);
        }
        for and_b in lbn.child_rules("AndLetBinding") {
            if let Some(b) = and_b.child_rule("LetBindingBody") {
                bodies.push(b);
            }
        }

        for b in bodies {
            if let Some(vi) = b.child_rule("ValIdent") {
                let raw_name = clean_val_ident(vi);
                let sym = clean_sym(&format!("{}__{raw_name}", self.mod_name));
                if let Some(sb) = b.child_rule("StrictBinding") {
                    let mut env = BTreeMap::new();
                    let mut scope = BTreeSet::new();
                    let mut pnames = Vec::new();
                    if let Some(fp) = sb.child_rule("FunParams") {
                        for p in extract_fun_params(fp) {
                            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&p)));
                            env.insert(
                                p,
                                Binding::Val {
                                    var: pv.clone(),
                                    is_float: false,
                                },
                            );
                            scope.insert(pv.clone());
                            pnames.push(pv);
                        }
                    }
                    // Handle `let rec f x = function | ...` OR `let rec f = function | ...`
                    if let Some(mc) = extract_function_match_cases(sb) {
                        let arg_v = self.fresh.fresh("_farg");
                        scope.insert(arg_v.clone());
                        pnames.push(arg_v.clone());
                        let body_e = self.lower_match_cases(&arg_v, mc, &env, &scope)?;
                        self.funcs.push(simple_fn(sym, true, pnames, body_e));
                        continue;
                    }
                    if let Some(fb) = sb.child_rule("FunBody")
                        && let Some(se) = fb.child_rule("SeqExpr")
                    {
                        let res = self.lower_seq_expr(se, &env, &scope)?;
                        self.fn_ret_float.insert(sym.clone(), res.is_float);
                        self.funcs.push(simple_fn(sym, true, pnames, res.expr));
                        continue;
                    }
                    let Some(se) = sb.child_rule("SeqExpr") else {
                        return Err(unsupported_declaration(b));
                    };
                    let res = self.lower_seq_expr(se, &env, &scope)?;
                    self.fn_ret_float.insert(sym.clone(), res.is_float);
                    self.funcs.push(simple_fn(sym, true, pnames, res.expr));
                } else if let Some(se) = b.child_rule("SeqExpr") {
                    let res = self.lower_seq_expr(se, &BTreeMap::new(), &BTreeSet::new())?;
                    self.funcs.push(simple_fn(sym, true, Vec::new(), res.expr));
                } else {
                    return Err(unsupported_declaration(b));
                }
            } else if let Some(pat) = b.child_rule("Pattern") {
                // `let () = ...` / `let _ = ...` entry expression; any other pattern, or one
                // outside the entry file, is unsupported (ADR 0051).
                let pat_txt = pat.collect_text();
                if is_entry
                    && (pat_txt.trim() == "()" || pat_txt.trim() == "_")
                    && let Some(se) = b.child_rule("SeqExpr")
                {
                    let sym = clean_sym(&format!("{}__main_entry", self.mod_name));
                    let res = self.lower_seq_expr(se, &BTreeMap::new(), &BTreeSet::new())?;
                    self.entry_target = Some(sym.clone());
                    self.funcs.push(simple_fn(sym, true, Vec::new(), res.expr));
                } else {
                    return Err(unsupported_declaration(b));
                }
            } else if (b.has_token("()") || b.child_rule("SimplePattern").is_some())
                && is_entry
                && let Some(se) = b.child_rule("SeqExpr")
            {
                let sym = clean_sym(&format!("{}__main_entry", self.mod_name));
                let res = self.lower_seq_expr(se, &BTreeMap::new(), &BTreeSet::new())?;
                self.entry_target = Some(sym.clone());
                self.funcs.push(simple_fn(sym, true, Vec::new(), res.expr));
            } else {
                return Err(unsupported_declaration(b));
            }
        }
        Ok(())
    }

    fn lower_seq_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(expr_n) = node.child_rule("Expr") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let head = self.lower_expr(expr_n, env, scope)?;
        if let Some(tail_n) = node.child_rule("SeqExpr") {
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_seq_expr(tail_n, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
            });
        }
        Ok(head)
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // SimpleExpr <- rhs (array field assignment `a.(i) <- v`)
        if let Some(se) = node.child_rule("SimpleExpr")
            && let Some(rhs_e) = node.child_rule("Expr")
        {
            let rhs = self.lower_expr(rhs_e, env, scope)?.expr;
            if let Some(sd) = se.child_rule("SimpleDot")
                && let Some(arr_sd) = sd.child_rule("SimpleDot")
                && let Some(idx_seq) = sd.child_rule("SeqExpr")
            {
                let arr = self.lower_simple_dot(arr_sd, env, scope)?.expr;
                let idx = self.lower_seq_expr(idx_seq, env, scope)?.expr;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![arr, idx, rhs],
                )));
            }
            return Ok(TypedExpr::scalar(unit()));
        }
        // TupleExpr := Expr (ref assignment)
        if let Some(te) = node.child_rule("TupleExpr") {
            if let Some(rhs_e) = node.child_rule("Expr") {
                let lhs = self.lower_tuple_expr(te, env, scope)?.expr;
                let rhs = self.lower_expr(rhs_e, env, scope)?.expr;
                return Ok(TypedExpr::scalar(prim(PrimOp::RefSet, vec![lhs, rhs])));
            }
            return self.lower_tuple_expr(te, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_tuple_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let elems = node.child_rules("TupleElem");
        if !elems.is_empty() {
            let mut exprs = Vec::with_capacity(elems.len());
            for el in elems {
                if let Some(oe) = el.child_rule("OrExpr") {
                    exprs.push(self.lower_or_expr(oe, env, scope)?.expr);
                } else if let Some(se) = el.child_rule("SimpleExpr") {
                    exprs.push(self.lower_simple_expr(se, env, scope)?.expr);
                }
            }
            let n = exprs.len();
            let (tag, cname) = match n {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                k => {
                    let nm = format!("_Tuple{k}");
                    let t = self.ctors.get_or_register(&nm, k);
                    (t, nm)
                }
            };
            return Ok(TypedExpr::scalar(make_con(tag, cname, exprs)));
        }
        if let Some(oe) = node.child_rule("OrExpr") {
            return self.lower_or_expr(oe, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_or_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs = self.lower_and_expr(node.child_rule("AndExpr").unwrap(), env, scope)?;
        if let Some(rhs) = node.child_rule("OrExpr") {
            let r = self.lower_or_expr(rhs, env, scope)?;
            return Ok(TypedExpr::scalar(if_else(lhs.expr, bool_lit(true), r.expr)));
        }
        Ok(lhs)
    }

    fn lower_and_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs = self.lower_cmp_expr(node.child_rule("CmpExpr").unwrap(), env, scope)?;
        if let Some(rhs) = node.child_rule("AndExpr") {
            let r = self.lower_and_expr(rhs, env, scope)?;
            return Ok(TypedExpr::scalar(if_else(
                lhs.expr,
                r.expr,
                bool_lit(false),
            )));
        }
        Ok(lhs)
    }

    fn lower_cmp_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rhs = self.lower_concat_expr(node.child_rule("ConcatExpr").unwrap(), env, scope)?;
        if let Some(lhs_n) = node.child_rule("CmpExpr") {
            let lhs = self.lower_cmp_expr(lhs_n, env, scope)?;
            let op_txt = node
                .child_rule("Op0")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "=".to_owned());
            let op_txt = op_txt.trim();
            let is_f = lhs.is_float || rhs.is_float;
            let prim_op = match (op_txt, is_f) {
                ("=", true) | ("==", true) => PrimOp::FEq,
                ("<>", true) | ("!=", true) => PrimOp::FNe,
                ("<", true) => PrimOp::FLt,
                ("<=", true) => PrimOp::FLe,
                (">", true) => PrimOp::FGt,
                (">=", true) => PrimOp::FGe,
                ("=", false) | ("==", false) => PrimOp::Eq,
                ("<>", false) | ("!=", false) => PrimOp::Ne,
                ("<", false) => PrimOp::Lt,
                ("<=", false) => PrimOp::Le,
                (">", false) => PrimOp::Gt,
                (">=", false) => PrimOp::Ge,
                _ => PrimOp::Eq,
            };
            return Ok(TypedExpr::scalar(prim(prim_op, vec![lhs.expr, rhs.expr])));
        }
        Ok(rhs)
    }

    fn lower_concat_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs = self.lower_cons_expr(node.child_rule("ConsExpr").unwrap(), env, scope)?;
        if let Some(rhs) = node.child_rule("ConcatExpr") {
            let r = self.lower_concat_expr(rhs, env, scope)?;
            let op = node
                .child_rule("Op1")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "^".to_owned());
            if op.trim() == "^" {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::Append,
                    vec![lhs.expr, r.expr],
                )));
            }
            return Ok(TypedExpr::scalar(lhs.expr));
        }
        Ok(lhs)
    }

    fn lower_cons_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let head = self.lower_add_expr(node.child_rule("AddExpr").unwrap(), env, scope)?;
        if let Some(tail) = node.child_rule("ConsExpr") {
            let t = self.lower_cons_expr(tail, env, scope)?;
            return Ok(TypedExpr::scalar(make_con(
                TAG_CONS,
                "_Cons",
                vec![head.expr, t.expr],
            )));
        }
        Ok(head)
    }

    fn lower_add_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rhs = self.lower_mul_expr(node.child_rule("MulExpr").unwrap(), env, scope)?;
        if let Some(lhs_n) = node.child_rule("AddExpr") {
            let lhs = self.lower_add_expr(lhs_n, env, scope)?;
            let op = node
                .child_rule("Op2")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "+".to_owned());
            return Ok(match op.trim() {
                "+." => TypedExpr::float(prim(PrimOp::FAdd, vec![lhs.expr, rhs.expr])),
                "-." => TypedExpr::float(prim(PrimOp::FSub, vec![lhs.expr, rhs.expr])),
                "+" => TypedExpr::scalar(prim(PrimOp::Add, vec![lhs.expr, rhs.expr])),
                "-" => TypedExpr::scalar(prim(PrimOp::Sub, vec![lhs.expr, rhs.expr])),
                _ => lhs,
            });
        }
        Ok(rhs)
    }

    fn lower_mul_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rhs = self.lower_pow_expr(node.child_rule("PowExpr").unwrap(), env, scope)?;
        if let Some(lhs_n) = node.child_rule("MulExpr") {
            let lhs = self.lower_mul_expr(lhs_n, env, scope)?;
            let op = node
                .child_rule("Op3")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "*".to_owned());
            return Ok(match op.trim() {
                "*." => TypedExpr::float(prim(PrimOp::FMul, vec![lhs.expr, rhs.expr])),
                "/." => TypedExpr::float(prim(PrimOp::FDiv, vec![lhs.expr, rhs.expr])),
                "*" => TypedExpr::scalar(prim(PrimOp::Mul, vec![lhs.expr, rhs.expr])),
                "/" => TypedExpr::scalar(prim(PrimOp::Div, vec![lhs.expr, rhs.expr])),
                "mod" => TypedExpr::scalar(prim(PrimOp::Mod, vec![lhs.expr, rhs.expr])),
                "land" => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![lhs.expr, rhs.expr])),
                "lor" => TypedExpr::scalar(prim(PrimOp::BitOr, vec![lhs.expr, rhs.expr])),
                "lxor" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![lhs.expr, rhs.expr])),
                _ => lhs,
            });
        }
        Ok(rhs)
    }

    fn lower_pow_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs = self.lower_unary_expr(node.child_rule("UnaryExpr").unwrap(), env, scope)?;
        if let Some(rhs_n) = node.child_rule("PowExpr") {
            let rhs = self.lower_pow_expr(rhs_n, env, scope)?;
            let op = node
                .child_rule("Op4")
                .map(|t| t.collect_text())
                .unwrap_or_default();
            let op = op.trim();
            if op == "lsl" {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::Shl,
                    vec![lhs.expr, rhs.expr],
                )));
            }
            if op == "lsr" {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::LShr,
                    vec![lhs.expr, rhs.expr],
                )));
            }
            if op == "asr" {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::AShr,
                    vec![lhs.expr, rhs.expr],
                )));
            }
        }
        Ok(lhs)
    }

    fn lower_unary_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(inner) = node.child_rule("UnaryExpr") {
            let v = self.lower_unary_expr(inner, env, scope)?;
            if node.child_rule("MinusDot").is_some() {
                return Ok(TypedExpr::float(prim(PrimOp::FNeg, vec![v.expr])));
            }
            if node.child_rule("Minus").is_some() {
                return Ok(if v.is_float {
                    TypedExpr::float(prim(PrimOp::FNeg, vec![v.expr]))
                } else {
                    TypedExpr::scalar(prim(PrimOp::Neg, vec![v.expr]))
                });
            }
            return Ok(v);
        }
        if let Some(ae) = node.child_rule("AppExpr") {
            return self.lower_app_expr(ae, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_app_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(inner) = node.child_rule("AppExpr") {
            return self.lower_app_expr(inner, env, scope);
        }
        if let Some(ac) = node.child_rule("AppCore") {
            return self.lower_app_core(ac, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_app_core(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(oe) = node.child_rule("OpenExpr") {
            return self.lower_open_expr(oe, env, scope);
        }
        if let Some(cl) = node.child_rule("ConstrLongident")
            && let Some(arg_se) = node.child_rule("SimpleExpr")
        {
            let full_ctor = short_ctor_name(&cl.collect_text());
            let arg = self.lower_simple_expr(arg_se, env, scope)?;
            if full_ctor == "Some" {
                return Ok(TypedExpr::scalar(make_con(
                    TAG_SOME,
                    "Some",
                    vec![arg.expr],
                )));
            }
            let inferred_arity = if !self.known_ctors.contains_key(&full_ctor)
                && let FrontendExpr::MakeCon {
                    ctor_name,
                    fields: tf,
                    ..
                } = &arg.expr
                && ctor_name.starts_with("_Tuple")
            {
                tf.len()
            } else {
                1
            };
            let (cname, tag, arity) = self.resolve_ctor(&full_ctor, inferred_arity);
            let mut fields = vec![arg.expr];
            if arity > 1
                && let FrontendExpr::MakeCon { fields: tf, .. } = &fields[0]
                && tf.len() == arity
            {
                fields = tf.clone();
            }
            return Ok(TypedExpr::scalar(make_con(tag, cname, fields)));
        }
        let las = node.child_rules("LabeledArg");
        if las.is_empty() {
            if let Some(se) = node.child_rule("SimpleExpr") {
                return self.lower_simple_expr(se, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }
        let fn_se = node.child_rule("SimpleExpr").unwrap();
        let mut arg_nodes = Vec::with_capacity(las.len());
        for la in &las {
            if let Some(se) = la.child_rule("SimpleExpr") {
                arg_nodes.push(se);
            }
        }
        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in &arg_nodes {
            args.push(self.lower_simple_expr(an, env, scope)?);
        }

        if let Some(path) = simple_expr_path(fn_se) {
            return self.lower_ocaml_call(&path, &arg_nodes, args, env, scope);
        }

        let callee = self.lower_simple_expr(fn_se, env, scope)?;
        Ok(TypedExpr::scalar(call_closure(
            callee.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    fn lower_ocaml_call(
        &mut self,
        path: &[String],
        arg_nodes: &[&CstNode],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let joined = path.join(".");
        match joined.as_str() {
            "ref" if args.len() == 1 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefNew,
                    vec![args[0].expr.clone()],
                )));
            }
            "not" if args.len() == 1 => {
                return Ok(TypedExpr::scalar(if_else(
                    args[0].expr.clone(),
                    bool_lit(false),
                    bool_lit(true),
                )));
            }
            "int_of_float" if args.len() == 1 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::FloatToInt,
                    vec![args[0].expr.clone()],
                )));
            }
            "float_of_int" if args.len() == 1 => {
                return Ok(TypedExpr::float(prim(
                    PrimOp::IntToFloat,
                    vec![args[0].expr.clone()],
                )));
            }
            "Char.chr" | "Char.code" if args.len() == 1 => {
                return Ok(TypedExpr::scalar(args[0].expr.clone()));
            }
            "Array.make" if args.len() == 2 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArrayNew,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                )));
            }
            "Bytes.make" if args.len() == 2 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::BytesNew,
                    vec![args[0].expr.clone()],
                )));
            }
            "Bytes.get" if args.len() == 2 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::BytesGet,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                )));
            }
            "Bytes.set" if args.len() == 3 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::BytesSet,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                )));
            }
            "print_int" if args.len() == 1 => {
                let pv = self.fresh.fresh("_pi");
                return Ok(TypedExpr::scalar(let_in(
                    pv,
                    rt_putstr(prim(PrimOp::IntToStr, vec![args[0].expr.clone()])),
                    unit(),
                )));
            }
            "print_string" if args.len() == 1 => {
                let pv = self.fresh.fresh("_ps");
                return Ok(TypedExpr::scalar(let_in(
                    pv,
                    rt_putstr(args[0].expr.clone()),
                    unit(),
                )));
            }
            "print_endline" if args.len() == 1 => {
                let pv = self.fresh.fresh("_pe");
                return Ok(TypedExpr::scalar(let_in(
                    pv,
                    mimoid_lang_common::ir::rt_println(args[0].expr.clone(), &mut self.fresh),
                    unit(),
                )));
            }
            "string_of_int" if args.len() == 1 => {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::IntToStr,
                    vec![args[0].expr.clone()],
                )));
            }
            "print_newline" => {
                let pv = self.fresh.fresh("_pnl");
                return Ok(TypedExpr::scalar(let_in(
                    pv,
                    rt_putstr(str_lit("\n")),
                    unit(),
                )));
            }
            "Printf.printf" | "Printf.eprintf" if !args.is_empty() => {
                if let FrontendExpr::StrLit(ref fmt) = args[0].expr {
                    let s = lower_ocaml_printf_fmt(fmt, &args[1..]);
                    let pv = self.fresh.fresh("_pf");
                    return Ok(TypedExpr::scalar(let_in(pv, rt_putstr(s), unit())));
                }
            }
            "Printf.sprintf" if !args.is_empty() => {
                if let FrontendExpr::StrLit(ref fmt) = args[0].expr {
                    return Ok(TypedExpr::scalar(lower_ocaml_printf_fmt(fmt, &args[1..])));
                }
            }
            "raise" if args.len() == 1 => {
                return Ok(TypedExpr::scalar(throw_expr(args[0].expr.clone())));
            }
            "perform" if arg_nodes.len() == 1 => {
                let (eff_op, eff_args) = self.extract_performed_effect(arg_nodes[0], env, scope)?;
                return Ok(TypedExpr::scalar(perform(None, eff_op, eff_args)));
            }
            "continue" if args.len() >= 2 => {
                return Ok(TypedExpr::scalar(resume_expr(args[1].expr.clone())));
            }
            "try_with" | "match_with" | "Effect.Deep.try_with" | "Effect.Deep.match_with"
                if arg_nodes.len() == 3 =>
            {
                let comp = call_closure(args[0].expr.clone(), vec![args[1].expr.clone()]);
                let (handlers, ret_opt) =
                    self.extract_effect_handler_record(arg_nodes[2], env, scope)?;
                return Ok(TypedExpr::scalar(handle_expr(comp, handlers, ret_opt)));
            }
            _ => {}
        }

        if path.len() == 1 {
            let raw = &path[0];
            if let Some(Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float,
            }) = env.get(raw).cloned()
            {
                let mut arg_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                if arg_exprs.len() < arity {
                    let rem = arity - arg_exprs.len();
                    return Ok(TypedExpr::scalar(
                        self.partial_app_closure(&sym, arg_exprs, caps, rem),
                    ));
                }
                if arg_exprs.len() > arity {
                    let rest = arg_exprs.split_off(arity);
                    let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                    full_args.extend(arg_exprs);
                    return Ok(TypedExpr::scalar(call_closure(app(sym, full_args), rest)));
                }
                let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                full_args.extend(arg_exprs);
                return Ok(TypedExpr {
                    expr: app(sym, full_args),
                    is_float: ret_float,
                });
            }
            if let Some(Binding::Val { var: v, .. }) = env.get(raw) {
                return Ok(TypedExpr::scalar(call_closure(
                    var(v),
                    args.into_iter().map(|a| a.expr).collect(),
                )));
            }
            if let Some(&arity) = self.module_fns.get(raw) {
                let sym = clean_sym(&format!("{}__{raw}", self.mod_name));
                let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
                let mut arg_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                if arg_exprs.len() < arity {
                    let rem = arity - arg_exprs.len();
                    return Ok(TypedExpr::scalar(self.partial_app_closure(
                        &sym,
                        arg_exprs,
                        Vec::new(),
                        rem,
                    )));
                }
                if arg_exprs.len() > arity {
                    let rest = arg_exprs.split_off(arity);
                    return Ok(TypedExpr::scalar(call_closure(app(sym, arg_exprs), rest)));
                }
                return Ok(TypedExpr {
                    expr: app(sym, arg_exprs),
                    is_float: ret_f,
                });
            }
            // Indirect variable call or closure parameter call
            return Ok(TypedExpr::scalar(call_closure(
                var(clean_sym(raw)),
                args.into_iter().map(|a| a.expr).collect(),
            )));
        }

        // Cross-module call e.g. `Lib_ml.sum_tree` -> `Lib_ml__sum_tree`
        let full = path.join("__");
        let sym = clean_sym(&full);
        let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
        Ok(TypedExpr {
            expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
            is_float: ret_f,
        })
    }

    fn extract_performed_effect(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<(String, Vec<FrontendExpr>), String> {
        let inner = unwrap_simple_parens_seq(se);
        // Look inside `inner` for `AppCore -> ConstrLongident (SimpleExpr)?`
        if let Some(ac) = inner.find_first("AppCore")
            && let Some(cl) = ac.child_rule("ConstrLongident")
        {
            let op = short_ctor_name(&cl.collect_text());
            let arg = if let Some(s) = ac.child_rule("SimpleExpr") {
                vec![self.lower_simple_expr(s, env, scope)?.expr]
            } else {
                Vec::new()
            };
            return Ok((op, arg));
        }
        if let Some(cl) = inner.find_first("ConstrLongident") {
            return Ok((short_ctor_name(&cl.collect_text()), Vec::new()));
        }
        Ok((short_ctor_name(&inner.collect_text()), Vec::new()))
    }

    #[allow(clippy::type_complexity)]
    fn extract_effect_handler_record(
        &mut self,
        rec_se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<(Vec<FrontendHandler>, Option<(String, Box<FrontendExpr>)>), String> {
        let Some(rc) = rec_se.find_first("RecordExprContent") else {
            return Ok((Vec::new(), None));
        };
        let mut handlers = Vec::new();
        let mut ret_opt = None;

        for field in rc.child_rules("RecordExprField") {
            let fname = field
                .child_rule("LabelLongident")
                .map(|l| l.collect_text().trim().to_owned())
                .unwrap_or_default();
            let Some(val_e) = field.child_rule("Expr") else {
                continue;
            };
            if fname == "retc" {
                // retc = (fun x -> x * 2)
                if let Some(oe) = val_e.find_first("OpenExpr")
                    && oe.has_token("fun")
                    && let Some(fb) = oe.child_rule("FunBody")
                    && let Some(se) = fb.child_rule("SeqExpr")
                {
                    let pnames = oe
                        .child_rule("FunParams")
                        .map(extract_fun_params)
                        .unwrap_or_else(|| vec!["_r".to_owned()]);
                    let rv = self.fresh.fresh(&format!("_{}", clean_sym(&pnames[0])));
                    let mut env2 = env.clone();
                    env2.insert(
                        pnames[0].clone(),
                        Binding::Val {
                            var: rv.clone(),
                            is_float: false,
                        },
                    );
                    let mut s2 = scope.clone();
                    s2.insert(rv.clone());
                    let ret_e = self.lower_seq_expr(se, &env2, &s2)?.expr;
                    ret_opt = Some((rv, Box::new(ret_e)));
                }
            } else if fname == "effc" {
                // effc = fun (type a) (eff : a Effect.t) -> match eff with | Ctor [p] -> Some (fun k -> ...) | _ -> None
                if let Some(mcs) = val_e.find_first("MatchCases") {
                    for mc in mcs.child_rules("MatchCase") {
                        let Some(pat_n) = mc.child_rule("Pattern") else {
                            continue;
                        };
                        let pat = self.lower_pattern(pat_n)?;
                        let Pat::Con { ctor, args, .. } = pat else {
                            continue;
                        };
                        let Some(arm_seq) = mc.child_rule("SeqExpr") else {
                            continue;
                        };
                        // Find inner `fun (k : ...) -> <handler_body>` inside `Some (...)`
                        let Some(cont_fun_oe) = arm_seq.find_first("OpenExpr") else {
                            continue;
                        };
                        let Some(fb) = cont_fun_oe.child_rule("FunBody") else {
                            continue;
                        };
                        let Some(body_seq) = fb.child_rule("SeqExpr") else {
                            continue;
                        };
                        let mut env2 = env.clone();
                        let mut s2 = scope.clone();
                        let mut params = Vec::new();
                        for a in args {
                            let pname = match a {
                                Pat::Var(v) => v,
                                _ => "_p".to_owned(),
                            };
                            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                            env2.insert(
                                pname,
                                Binding::Val {
                                    var: pv.clone(),
                                    is_float: false,
                                },
                            );
                            s2.insert(pv.clone());
                            params.push(pv);
                        }
                        let h_body = self.lower_seq_expr(body_seq, &env2, &s2)?.expr;
                        handlers.push(FrontendHandler {
                            op: short_ctor_name(&ctor),
                            params,
                            kind: HandlerKind::GeneralCont,
                            body: h_body,
                        });
                    }
                }
            }
        }
        Ok((handlers, ret_opt))
    }

    fn lower_open_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(lsi) = oe.child_rule("LocalStructureItem")
            && let Some(body_seq) = oe.child_rule("SeqExpr")
        {
            self.register_local_structure_item(lsi);
            return self.lower_seq_expr(body_seq, env, scope);
        }
        if let Some(lb) = oe.child_rule("LetBindings")
            && let Some(lbn) = lb.child_rule("LetBindingsNoExt")
            && let Some(body_seq) = oe.child_rule("SeqExpr")
        {
            return self.lower_local_let_in(lbn, body_seq, env, scope);
        }
        if oe.has_token("function")
            && let Some(mc) = oe.child_rule("MatchCases")
        {
            let av = self.fresh.fresh("_farg");
            let mut s2 = scope.clone();
            s2.insert(av.clone());
            let body = self.lower_match_cases(&av, mc, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![av], body, scope)));
        }
        if oe.has_token("fun")
            && let Some(fb) = oe.child_rule("FunBody")
        {
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let pnames = oe
                .child_rule("FunParams")
                .map(extract_fun_params)
                .unwrap_or_default();
            let mut pvars = Vec::with_capacity(pnames.len());
            for p in pnames {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&p)));
                env2.insert(
                    p,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                    },
                );
                scope2.insert(pv.clone());
                pvars.push(pv);
            }
            let body_e = if let Some(se) = fb.child_rule("SeqExpr") {
                self.lower_seq_expr(se, &env2, &scope2)?.expr
            } else if let Some(mc) = fb.child_rule("MatchCases") {
                let av = self.fresh.fresh("_farg");
                scope2.insert(av.clone());
                pvars.push(av.clone());
                self.lower_match_cases(&av, mc, &env2, &scope2)?
            } else {
                unit()
            };
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }
        if oe.has_token("match")
            && let Some(se) = oe.child_rule("SeqExpr")
            && let Some(mc) = oe.child_rule("MatchCases")
        {
            let scrut = self.lower_seq_expr(se, env, scope)?.expr;
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let body = self.lower_match_cases(&sv, mc, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }
        if oe.has_token("try")
            && let Some(se) = oe.child_rule("SeqExpr")
            && let Some(mc) = oe.child_rule("MatchCases")
        {
            let try_t = self.lower_seq_expr(se, env, scope)?;
            let ex_v = self.fresh.fresh("_ex");
            let mut s2 = scope.clone();
            s2.insert(ex_v.clone());
            let handler_e = self.lower_match_cases(&ex_v, mc, env, &s2)?;
            return Ok(TypedExpr {
                expr: try_catch(try_t.expr, ex_v, handler_e),
                is_float: try_t.is_float,
            });
        }
        if oe.has_token("if") {
            let cond_s = oe.child_rule("SeqExpr").unwrap();
            let cond = self.lower_seq_expr(cond_s, env, scope)?.expr;
            let exprs = oe.child_rules("Expr");
            let then_t = self.lower_expr(exprs[0], env, scope)?;
            let else_t = if let Some(e1) = exprs.get(1) {
                self.lower_expr(e1, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
            });
        }
        if oe.has_token("while") {
            let seqs = oe.child_rules("SeqExpr");
            let cond = self.lower_seq_expr(seqs[0], env, scope)?.expr;
            let body = self.lower_seq_expr(seqs[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_local_let_in(
        &mut self,
        lbn: &CstNode,
        body_seq: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut bodies = Vec::new();
        if let Some(b) = lbn.child_rule("LetBindingBody") {
            bodies.push(b);
        }
        for and_b in lbn.child_rules("AndLetBinding") {
            if let Some(b) = and_b.child_rule("LetBindingBody") {
                bodies.push(b);
            }
        }
        let mut env_after = env.clone();
        let mut scope_after = scope.clone();

        let mut fn_defs = Vec::new();
        let mut val_defs = Vec::new();
        for b in bodies {
            if let Some(vi) = b.child_rule("ValIdent") {
                let raw = clean_val_ident(vi);
                if let Some(sb) = b.child_rule("StrictBinding")
                    && (sb.child_rule("FunParams").is_some()
                        || extract_function_match_cases(sb).is_some())
                {
                    fn_defs.push((raw, sb));
                    continue;
                }
                val_defs.push((raw, b));
            } else {
                val_defs.push(("_".to_owned(), b));
            }
        }

        if !fn_defs.is_empty() {
            let mut placeholders = Vec::new();
            for (raw, sb) in &fn_defs {
                let sym = self
                    .fresh
                    .fresh(&format!("{}__{}", self.mod_name, clean_sym(raw)));
                let raw_arity = count_strict_arity(sb);
                env_after.insert(
                    raw.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: Vec::new(),
                        arity: raw_arity,
                        ret_float: false,
                    },
                );
                placeholders.push((raw.clone(), *sb, sym));
            }
            for (raw, sb, sym) in placeholders {
                let mut inner_env = env_after.clone();
                let mut inner_scope = scope_after.clone();
                let mut pvars = Vec::new();
                if let Some(fp) = sb.child_rule("FunParams") {
                    for p in extract_fun_params(fp) {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&p)));
                        inner_env.insert(
                            p,
                            Binding::Val {
                                var: pv.clone(),
                                is_float: false,
                            },
                        );
                        inner_scope.insert(pv.clone());
                        pvars.push(pv);
                    }
                }
                let farg_v = if extract_function_match_cases(sb).is_some() {
                    let av = self.fresh.fresh("_farg");
                    inner_scope.insert(av.clone());
                    pvars.push(av.clone());
                    Some(av)
                } else {
                    None
                };

                let tmp_body = if let Some(ref av) = farg_v {
                    let mc = extract_function_match_cases(sb).unwrap();
                    self.lower_match_cases(av, mc, &inner_env, &inner_scope)?
                } else if let Some(se) = sb
                    .child_rule("FunBody")
                    .and_then(|fb| fb.child_rule("SeqExpr"))
                {
                    self.lower_seq_expr(se, &inner_env, &inner_scope)?.expr
                } else if let Some(se) = sb.child_rule("SeqExpr") {
                    self.lower_seq_expr(se, &inner_env, &inner_scope)?.expr
                } else {
                    unit()
                };

                let bound: BTreeSet<String> = pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&tmp_body, &bound, &mut fvs);
                let caps: Vec<String> = fvs
                    .into_iter()
                    .filter(|v| scope_after.contains(v))
                    .collect();

                let final_body = if caps.is_empty() {
                    tmp_body
                } else {
                    env_after.insert(
                        raw.clone(),
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: caps.clone(),
                            arity: pvars.len(),
                            ret_float: false,
                        },
                    );
                    inner_env.insert(
                        raw,
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: caps.clone(),
                            arity: pvars.len(),
                            ret_float: false,
                        },
                    );
                    if let Some(ref av) = farg_v {
                        let mc = extract_function_match_cases(sb).unwrap();
                        self.lower_match_cases(av, mc, &inner_env, &inner_scope)?
                    } else if let Some(se) = sb
                        .child_rule("FunBody")
                        .and_then(|fb| fb.child_rule("SeqExpr"))
                    {
                        self.lower_seq_expr(se, &inner_env, &inner_scope)?.expr
                    } else if let Some(se) = sb.child_rule("SeqExpr") {
                        self.lower_seq_expr(se, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    }
                };
                let mut full_params = caps.clone();
                full_params.extend(pvars);
                self.funcs
                    .push(simple_fn(sym, false, full_params, final_body));
            }
            return self.lower_seq_expr(body_seq, &env_after, &scope_after);
        }

        if let Some((raw, b)) = val_defs.first() {
            let rhs_se = b
                .child_rule("StrictBinding")
                .and_then(|sb| sb.child_rule("SeqExpr"))
                .or_else(|| b.child_rule("SeqExpr"));
            let rhs = match rhs_se {
                Some(s) => self.lower_seq_expr(s, env, scope)?,
                None => TypedExpr::scalar(unit()),
            };
            if let Some(pat_n) = b.child_rule("Pattern") {
                let pat = self.lower_pattern(pat_n)?;
                let sv = self.fresh.fresh("_lp");
                scope_after.insert(sv.clone());
                let body_fn = |p_env: &BTreeMap<String, String>,
                               p_scope: &BTreeSet<String>,
                               fr: &mut Fresh| {
                    let mut env2 = env_after.clone();
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                            },
                        );
                    }
                    let mut sub = LowerCtx {
                        ctors: self.ctors.clone(),
                        funcs: Vec::new(),
                        fresh: fr.clone(),
                        known_ctors: self.known_ctors.clone(),
                        records: self.records.clone(),
                        field_accessors: self.field_accessors.clone(),
                        fn_ret_float: self.fn_ret_float.clone(),
                        mod_name: self.mod_name.clone(),
                        module_fns: self.module_fns.clone(),
                        eta_cache: BTreeMap::new(),
                        entry_target: None,
                    };
                    let res = sub
                        .lower_seq_expr(body_seq, &env2, p_scope)
                        .map(|t| t.expr)
                        .unwrap_or_else(|_| unit());
                    *fr = sub.fresh;
                    res
                };
                let arm: PatArm<'_> = (pat, None, Box::new(body_fn));
                let empty = BTreeMap::new();
                let compiled =
                    compile_pat_arms(&sv, vec![arm], &empty, &scope_after, &mut self.fresh);
                return Ok(TypedExpr::scalar(let_in(sv, rhs.expr, compiled)));
            }
            let vn = self.fresh.fresh(&format!("_{}", clean_sym(raw)));
            env_after.insert(
                raw.clone(),
                Binding::Val {
                    var: vn.clone(),
                    is_float: rhs.is_float,
                },
            );
            scope_after.insert(vn.clone());
            let tail = self.lower_seq_expr(body_seq, &env_after, &scope_after)?;
            return Ok(TypedExpr {
                expr: let_in(vn, rhs.expr, tail.expr),
                is_float: tail.is_float,
            });
        }

        self.lower_seq_expr(body_seq, &env_after, &scope_after)
    }

    fn lower_simple_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(sd) = node.child_rule("SimpleDot") {
            return self.lower_simple_dot(sd, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_simple_dot(
        &mut self,
        sd: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(inner_sd) = sd.child_rule("SimpleDot") {
            let base = self.lower_simple_dot(inner_sd, env, scope)?;
            if let Some(idx_seq) = sd.child_rule("SeqExpr") {
                let idx = self.lower_seq_expr(idx_seq, env, scope)?.expr;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArrayGet,
                    vec![base.expr, idx],
                )));
            }
            if let Some(ll) = sd.child_rule("LabelLongident") {
                let fname = short_ctor_name(&ll.collect_text());
                if let Some(cands) = self.field_accessors.get(&fname) {
                    let mut alts = Vec::with_capacity(cands.len());
                    for (cname, tag, arity, idx) in cands {
                        let binds: Vec<String> =
                            (0..*arity).map(|_| self.fresh.fresh("_rf")).collect();
                        let body = var(&binds[*idx]);
                        alts.push(FrontendAlt {
                            tag: *tag,
                            ctor_name: cname.clone(),
                            bindings: binds,
                            body,
                        });
                    }
                    return Ok(TypedExpr::scalar(case_expr(base.expr, alts, None)));
                }
            }
            return Ok(base);
        }
        if let Some(sa) = sd.child_rule("SimpleAtom") {
            return self.lower_simple_atom(sa, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_simple_atom(
        &mut self,
        sa: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // !r
        if sa.child_rule("Bang").is_some()
            && let Some(inner) = sa.child_rule("SimpleAtom")
        {
            let r = self.lower_simple_atom(inner, env, scope)?;
            return Ok(TypedExpr::scalar(prim(PrimOp::RefGet, vec![r.expr])));
        }
        // [| e1; e2; ... |]
        if sa.child_rule("LBracketBar").is_some() {
            let mut items = Vec::new();
            if let Some(esl) = sa.child_rule("ExprSemiList") {
                for e in esl.child_rules("Expr") {
                    items.push(self.lower_expr(e, env, scope)?.expr);
                }
            }
            let arr_v = self.fresh.fresh("_arr");
            let len = items.len() as i64;
            let mut body = var(&arr_v);
            for (idx, it) in items.into_iter().enumerate().rev() {
                let sv = self.fresh.fresh("_as");
                body = let_in(
                    sv,
                    prim(PrimOp::ArraySet, vec![var(&arr_v), int(idx as i64), it]),
                    body,
                );
            }
            return Ok(TypedExpr::scalar(let_in(
                &arr_v,
                prim(PrimOp::ArrayNew, vec![int(len), int(0)]),
                body,
            )));
        }
        // [] or [e1; e2; ...]
        if sa.child_rule("LB").is_some() {
            if let Some(esl) = sa.child_rule("ExprSemiList") {
                let mut cur = make_con(TAG_NIL, "Nil", Vec::new());
                let es: Vec<&CstNode> = esl.child_rules("Expr");
                for e in es.into_iter().rev() {
                    let v = self.lower_expr(e, env, scope)?.expr;
                    cur = make_con(TAG_CONS, "_Cons", vec![v, cur]);
                }
                return Ok(TypedExpr::scalar(cur));
            }
            return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
        }
        // { f1 = v1; f2 = v2 }
        if let Some(rc) = sa.child_rule("RecordExprContent") {
            let mut fvals = BTreeMap::new();
            for rf in rc.child_rules("RecordExprField") {
                let fnm = rf
                    .child_rule("LabelLongident")
                    .map(|l| l.collect_text().trim().to_owned())
                    .unwrap_or_default();
                let val_e = if let Some(e) = rf.child_rule("Expr") {
                    self.lower_expr(e, env, scope)?.expr
                } else {
                    unit()
                };
                fvals.insert(fnm, val_e);
            }
            for rec in &self.records {
                if rec.fields.len() == fvals.len()
                    && rec.fields.iter().all(|f| fvals.contains_key(f))
                {
                    let args = rec
                        .fields
                        .iter()
                        .map(|f| fvals.get(f).cloned().unwrap_or_else(unit))
                        .collect();
                    return Ok(TypedExpr::scalar(make_con(rec.tag, rec.ctor.clone(), args)));
                }
            }
        }
        // (SeqExpr)
        if let Some(se) = sa.child_rule("SeqExpr") {
            return self.lower_seq_expr(se, env, scope);
        }
        // ()
        if sa.child_rule("LP").is_some() {
            return Ok(TypedExpr::scalar(unit()));
        }
        // Constant
        if let Some(c) = sa.child_rule("Constant") {
            return lower_constant(c);
        }
        // ConstrLongident (0-arg ctor like [], (), Empty, None, Rbset_ml.Empty, true, false)
        if let Some(cl) = sa.child_rule("ConstrLongident") {
            let full = cl.collect_text().trim().to_owned();
            if full == "true" {
                return Ok(TypedExpr::scalar(bool_lit(true)));
            }
            if full == "false" {
                return Ok(TypedExpr::scalar(bool_lit(false)));
            }
            if full == "()" {
                return Ok(TypedExpr::scalar(unit()));
            }
            let short = short_ctor_name(&full);
            if short == "[]" {
                return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
            }
            if short == "None" {
                return Ok(TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new())));
            }
            let (cname, tag, _) = self.resolve_ctor(&short, 0);
            return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
        }
        // ValLongident
        if let Some(vl) = sa.child_rule("ValLongident") {
            let txt = vl.collect_text();
            let tr = txt.trim();
            if let Some(b) = env.get(tr).cloned() {
                return Ok(self.eval_binding(&b));
            }
            if let Some(&arity) = self.module_fns.get(tr) {
                let sym = clean_sym(&format!("{}__{tr}", self.mod_name));
                if arity == 0 {
                    let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
                    return Ok(TypedExpr {
                        expr: app(sym, Vec::new()),
                        is_float: ret_f,
                    });
                }
                return Ok(TypedExpr::scalar(self.eta_closure(&sym, Vec::new(), arity)));
            }
            return Ok(TypedExpr::scalar(var(clean_sym(tr))));
        }
        Ok(TypedExpr::scalar(unit()))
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

    fn partial_app_closure(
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

    fn eval_binding(&mut self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val { var: v, is_float } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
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
                    }
                } else {
                    TypedExpr::scalar(self.eta_closure(sym, caps.clone(), *arity))
                }
            }
        }
    }

    fn resolve_ctor(&mut self, short: &str, arity: usize) -> (String, u32, usize) {
        if let Some(hit) = self.known_ctors.get(short) {
            return hit.clone();
        }
        let tag = self.ctors.get_or_register(short, arity);
        self.known_ctors
            .insert(short.to_owned(), (short.to_owned(), tag, arity));
        (short.to_owned(), tag, arity)
    }

    fn lower_match_cases(
        &mut self,
        sv: &str,
        mcs: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let arm_funcs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut arms: Vec<PatArm<'static>> = Vec::new();
        for mc in mcs.child_rules("MatchCase") {
            let pat = self.lower_pattern(mc.child_rule("Pattern").unwrap())?;
            let guard_seq = mc.child_rule("SeqExpr").filter(|_| mc.has_token("when"));
            let body_seq = mc.child_rules("SeqExpr").into_iter().last().cloned();

            let oe = env.clone();
            let ctors_s = self.ctors.clone();
            let known_s = self.known_ctors.clone();
            let recs_s = self.records.clone();
            let fields_s = self.field_accessors.clone();
            let rf_s = self.fn_ret_float.clone();
            let mn_s = self.mod_name.clone();
            let mf_s = self.module_fns.clone();
            let af_g = arm_funcs.clone();
            let af_b = arm_funcs.clone();

            let guard_cb = guard_seq.cloned().map(|gs| {
                let oe2 = oe.clone();
                let cs2 = ctors_s.clone();
                let ks2 = known_s.clone();
                let rs2 = recs_s.clone();
                let fs2 = fields_s.clone();
                let rf2 = rf_s.clone();
                let mn2 = mn_s.clone();
                let mf2 = mf_s.clone();
                Box::new(
                    move |p_env: &BTreeMap<String, String>,
                          p_scope: &BTreeSet<String>,
                          fr: &mut Fresh| {
                        let mut sub = LowerCtx {
                            ctors: cs2,
                            funcs: Vec::new(),
                            fresh: fr.clone(),
                            known_ctors: ks2,
                            records: rs2,
                            field_accessors: fs2,
                            fn_ret_float: rf2,
                            mod_name: mn2,
                            module_fns: mf2,
                            eta_cache: BTreeMap::new(),
                            entry_target: None,
                        };
                        let mut env2 = oe2;
                        for (k, v) in p_env {
                            env2.insert(
                                k.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float: false,
                                },
                            );
                        }
                        let r = sub.lower_seq_expr(&gs, &env2, p_scope);
                        *fr = sub.fresh;
                        af_g.borrow_mut().extend(sub.funcs);
                        r.map(|t| t.expr).unwrap_or_else(|_| bool_lit(false))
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

            arms.push((
                pat,
                guard_cb,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = LowerCtx {
                        ctors: ctors_s,
                        funcs: Vec::new(),
                        fresh: fr.clone(),
                        known_ctors: known_s,
                        records: recs_s,
                        field_accessors: fields_s,
                        fn_ret_float: rf_s,
                        mod_name: mn_s,
                        module_fns: mf_s,
                        eta_cache: BTreeMap::new(),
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
                    let e = body_seq
                        .as_ref()
                        .map(|bs| {
                            sub.lower_seq_expr(bs, &env2, p_scope)
                                .map(|t| t.expr)
                                .unwrap_or_else(|_| unit())
                        })
                        .unwrap_or_else(unit);
                    *fr = sub.fresh;
                    af_b.borrow_mut().extend(sub.funcs);
                    e
                }),
            ));
        }
        let empty = BTreeMap::new();
        let res = compile_pat_arms(sv, arms, &empty, scope, &mut self.fresh);
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        Ok(res)
    }

    fn lower_pattern(&mut self, node: &CstNode) -> Result<Pat, String> {
        if let Some(inner) = node.child_rule("Pattern") {
            let p = self.lower_pattern(inner)?;
            if node.has_token("as")
                && let Some(vi) = node.child_rule("ValIdent")
            {
                return Ok(Pat::As(clean_val_ident(vi), Box::new(p)));
            }
            if let Some(pt) = node.child_rule("PatTuple") {
                let p2 = self.lower_pat_tuple(pt)?;
                return Ok(Pat::Or(Box::new(p), Box::new(p2)));
            }
            return Ok(p);
        }
        if let Some(pt) = node.child_rule("PatTuple") {
            return self.lower_pat_tuple(pt);
        }
        Ok(Pat::Wild)
    }

    fn lower_pat_tuple(&mut self, node: &CstNode) -> Result<Pat, String> {
        let elems = node.child_rules("PatTupleElem");
        if !elems.is_empty() {
            let mut pats = Vec::with_capacity(elems.len());
            for el in elems {
                if let Some(pc) = el.child_rule("PatCons") {
                    pats.push(self.lower_pat_cons(pc)?);
                } else if let Some(sp) = el.child_rule("SimplePattern") {
                    pats.push(self.lower_simple_pattern(sp)?);
                }
            }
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
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: pats,
            });
        }
        if let Some(pc) = node.child_rule("PatCons") {
            return self.lower_pat_cons(pc);
        }
        Ok(Pat::Wild)
    }

    fn lower_pat_cons(&mut self, node: &CstNode) -> Result<Pat, String> {
        let pg = self.lower_pat_gen(node.child_rule("PatGen").unwrap())?;
        if let Some(tail) = node.child_rule("PatCons") {
            let t = self.lower_pat_cons(tail)?;
            return Ok(Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![pg, t],
            });
        }
        Ok(pg)
    }

    fn lower_pat_gen(&mut self, node: &CstNode) -> Result<Pat, String> {
        if let Some(cl) = node.child_rule("ConstrLongident") {
            let short = short_ctor_name(&cl.collect_text());
            let inner = if let Some(pg) = node.child_rule("PatGen") {
                self.lower_pat_gen(pg)?
            } else if let Some(sp) = node.child_rule("SimplePattern") {
                self.lower_simple_pattern(sp)?
            } else {
                Pat::Wild
            };
            if short == "Some" {
                return Ok(Pat::Con {
                    ctor: "Some".to_owned(),
                    tag: TAG_SOME,
                    args: vec![inner],
                });
            }
            let inferred_arity = if !self.known_ctors.contains_key(&short)
                && let Pat::Con { ctor, args: tf, .. } = &inner
                && ctor.starts_with("_Tuple")
            {
                tf.len()
            } else {
                1
            };
            let (cname, tag, arity) = self.resolve_ctor(&short, inferred_arity);
            let args = if arity > 1 {
                if let Pat::Con { args: tf, .. } = &inner
                    && tf.len() == arity
                {
                    tf.clone()
                } else {
                    vec![inner]
                }
            } else {
                vec![inner]
            };
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args,
            });
        }
        if let Some(sp) = node.child_rule("SimplePattern") {
            return self.lower_simple_pattern(sp);
        }
        Ok(Pat::Wild)
    }

    fn lower_simple_pattern(&mut self, sp: &CstNode) -> Result<Pat, String> {
        if sp.collect_text().trim() == "[]" {
            return Ok(Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            });
        }
        if let Some(p) = sp.child_rule("Pattern") {
            return self.lower_pattern(p);
        }
        if let Some(sc) = sp.child_rule("SignedConstant")
            && let Some(c) = sc.child_rule("Constant")
        {
            let te = lower_constant(c)?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if let Some(cl) = sp.child_rule("ConstrLongident") {
            let short = short_ctor_name(&cl.collect_text());
            if short == "None" {
                return Ok(Pat::Con {
                    ctor: "None".to_owned(),
                    tag: TAG_NONE,
                    args: Vec::new(),
                });
            }
            let (cname, tag, _) = self.resolve_ctor(&short, 0);
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: Vec::new(),
            });
        }
        if let Some(vi) = sp.child_rule("ValIdent") {
            return Ok(Pat::Var(clean_val_ident(vi)));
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

fn collect_let_binding_arities(lbn: &CstNode) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    if let Some(b) = lbn.child_rule("LetBindingBody")
        && let Some(vi) = b.child_rule("ValIdent")
    {
        let arity = b
            .child_rule("StrictBinding")
            .map(count_strict_arity)
            .unwrap_or(0);
        out.push((clean_val_ident(vi), arity));
    }
    for ab in lbn.child_rules("AndLetBinding") {
        if let Some(b) = ab.child_rule("LetBindingBody")
            && let Some(vi) = b.child_rule("ValIdent")
        {
            let arity = b
                .child_rule("StrictBinding")
                .map(count_strict_arity)
                .unwrap_or(0);
            out.push((clean_val_ident(vi), arity));
        }
    }
    out
}

fn extract_function_match_cases(sb: &CstNode) -> Option<&CstNode> {
    if let Some(fb) = sb.child_rule("FunBody")
        && let Some(mc) = fb.child_rule("MatchCases")
    {
        return Some(mc);
    }
    if let Some(se) = sb.child_rule("SeqExpr")
        && se.child_rule("SeqExpr").is_none()
        && let Some(e) = se.child_rule("Expr")
        && let Some(te) = e.child_rule("TupleExpr")
        && let Some(ore) = te.child_rule("OrExpr")
        && let Some(ande) = ore.child_rule("AndExpr")
        && let Some(cmpe) = ande.child_rule("CmpExpr")
        && let Some(conce) = cmpe.child_rule("ConcatExpr")
        && let Some(conse) = conce.child_rule("ConsExpr")
        && let Some(adde) = conse.child_rule("AddExpr")
        && let Some(mule) = adde.child_rule("MulExpr")
        && let Some(powe) = mule.child_rule("PowExpr")
        && let Some(une) = powe.child_rule("UnaryExpr")
        && let Some(ae) = une.child_rule("AppExpr")
        && let Some(ac) = ae.child_rule("AppCore")
        && let Some(oe) = ac.child_rule("OpenExpr")
        && oe.has_token("function")
    {
        return oe.child_rule("MatchCases");
    }
    None
}

fn count_strict_arity(sb: &CstNode) -> usize {
    let fp_cnt = sb
        .child_rule("FunParams")
        .map(|fp| fp.child_rules("FunParam").len())
        .unwrap_or(0);
    let extra = usize::from(extract_function_match_cases(sb).is_some());
    fp_cnt + extra
}

fn clean_val_ident(vi: &CstNode) -> String {
    vi.collect_text().trim().to_owned()
}

fn short_ctor_name(s: &str) -> String {
    s.trim().rsplit('.').next().unwrap_or(s.trim()).to_owned()
}

fn extract_fun_params(fp: &CstNode) -> Vec<String> {
    let mut out = Vec::new();
    for p in fp.child_rules("FunParam") {
        if let Some(spp) = p.child_rule("SimpleParamPattern")
            && let Some(sp) = spp.child_rule("SimplePattern")
        {
            let txt = sp.collect_text();
            let tr = txt.trim();
            if tr == "()" || tr == "_" {
                out.push("_".to_owned());
            } else if let Some(vi) = sp.child_rule("ValIdent") {
                out.push(clean_val_ident(vi));
            } else if let Some(tok) = find_first_token_kind(sp, "LidTok") {
                out.push(tok.text.clone());
            } else {
                out.push("_".to_owned());
            }
        }
    }
    out
}

fn unwrap_simple_parens_seq(se: &CstNode) -> &CstNode {
    if let Some(sd) = se.child_rule("SimpleDot")
        && let Some(sa) = sd.child_rule("SimpleAtom")
        && let Some(inner_seq) = sa.child_rule("SeqExpr")
        && let Some(e) = inner_seq.child_rule("Expr")
    {
        return e;
    }
    se
}

fn simple_expr_path(se: &CstNode) -> Option<Vec<String>> {
    let sd = se.child_rule("SimpleDot")?;
    let sa = sd.child_rule("SimpleAtom")?;
    let vl = sa.child_rule("ValLongident")?;
    Some(
        vl.collect_text()
            .trim()
            .split('.')
            .map(ToOwned::to_owned)
            .collect(),
    )
}

fn lower_constant(c: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_first_token_kind(c, "CharLit") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let code = if inner == "\\000" {
            0
        } else {
            unescape_string(inner)
                .chars()
                .next()
                .map(|ch| ch as i64)
                .unwrap_or(0)
        };
        return Ok(TypedExpr::scalar(int(code)));
    }
    if let Some(tok) = find_first_token_kind(c, "StringLit") {
        let inner = tok
            .text
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&tok.text);
        return Ok(TypedExpr::scalar(str_lit(unescape_string(inner))));
    }
    if let Some(tok) = find_first_token_kind(c, "FloatLit") {
        let clean: String = tok.text.chars().filter(|ch| *ch != '_').collect();
        let v: f64 = clean
            .parse()
            .map_err(|e| format!("bad OCaml float '{}': {e}", tok.text))?;
        return Ok(TypedExpr::float(float_lit(v)));
    }
    if let Some(tok) = find_first_token_kind(c, "IntLit") {
        let clean: String = tok.text.chars().filter(|ch| *ch != '_').collect();
        let v: i64 = clean
            .parse()
            .map_err(|e| format!("bad OCaml int '{}': {e}", tok.text))?;
        return Ok(TypedExpr::scalar(int(v)));
    }
    Ok(TypedExpr::scalar(int(0)))
}

fn lower_ocaml_printf_fmt(fmt: &str, args: &[TypedExpr]) -> FrontendExpr {
    let mut parts: Vec<FrontendExpr> = Vec::new();
    let mut lit = String::new();
    let mut chars = fmt.chars().peekable();
    let mut arg_idx = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '%'
            && let Some(&spec) = chars.peek()
        {
            chars.next();
            if spec == '%' {
                lit.push('%');
                continue;
            }
            if !lit.is_empty() {
                parts.push(str_lit(std::mem::take(&mut lit)));
            }
            if let Some(arg) = args.get(arg_idx) {
                arg_idx += 1;
                let part = match spec {
                    's' => arg.expr.clone(),
                    'c' => prim(PrimOp::CharToStr, vec![arg.expr.clone()]),
                    'f' if arg.is_float => prim(
                        PrimOp::IntToStr,
                        vec![prim(PrimOp::FloatToInt, vec![arg.expr.clone()])],
                    ),
                    _ => prim(PrimOp::IntToStr, vec![arg.expr.clone()]),
                };
                parts.push(part);
            }
            continue;
        }
        lit.push(ch);
    }
    if !lit.is_empty() || parts.is_empty() {
        parts.push(str_lit(lit));
    }
    let mut iter = parts.into_iter();
    let first = iter.next().unwrap();
    iter.fold(first, |acc, p| prim(PrimOp::Append, vec![acc, p]))
}

fn find_first_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for ch in &n.children {
        if let Some(hit) = find_first_token_kind(ch, kind) {
            return Some(hit);
        }
    }
    None
}
