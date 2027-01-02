//! Runtime implicit argument analysis, resolution, and default expression parsing (ADR 0336).

use super::erased::{self, is_zero};
use super::hole::{is_equality, is_kind};
use super::tables::{Tables, simple_name};
use super::{
    ClauseArg, FnSig, OpTree, clean_idr_name, extract_clause_lhs, extract_clause_lhs_from_ca,
    parse, split_qualified,
};
use mimoid_lang_common::names::{ModulePath, NameEnv, NameKind, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Quantity, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// How an eligible implicit parameter gets its value when omitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ImplicitKind {
    Plain,
    Auto,
    Default(String),
}

/// An eligible runtime implicit parameter of a function (quantity != 0, not `Type`, not `=`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ImplicitParam {
    pub name: String,
    pub ty: Ty,
    pub kind: ImplicitKind,
}

/// Summary of one function call inside a function body, for the needed-implicits fixpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ImplicitCallEdge {
    pub target_exact: Option<String>,
    pub target_qual: Option<ModulePath>,
    pub target_name: String,
    pub target_imports: Vec<ModulePath>,
    /// Explicit `{k = expr}` brace args: `(imp_name, caller_imp_indices_in_expr)`.
    pub named_deps: Vec<(String, Vec<usize>)>,
    /// Explicit positional args that directly read `caller_imp_indices` (to check `0`-erasure).
    pub raw_arg_reads: Vec<(usize, Vec<usize>)>,
    /// Explicit positional args whose variables/types depend on `caller_imp_indices`.
    pub arg_type_deps: Vec<Vec<usize>>,
    /// Explicit positional args that are `_` (which may unify with `arg_type_deps` / `return_deps`).
    pub wild_positions: Vec<usize>,
    pub return_deps: Vec<usize>,
}

/// Syntactic & type-dependency summary for one function, exported in `NameEnv`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FnCallAnalysis {
    /// Condition 1 (direct non-erased read outside call args) or Condition 2 (LHS pattern).
    pub direct: Vec<bool>,
    pub calls: Vec<ImplicitCallEdge>,
}

/// Collect `(binder_name, ImplicitKind)` pairs from a `LocalClaim`'s `TypeExpr` CST node.
pub(super) fn read_implicit_kinds(te: Option<&CstNode>) -> Vec<(String, ImplicitKind)> {
    let mut out = Vec::new();
    let mut cur = te;
    while let Some(node) = cur {
        let Some(b) = node.child_rule("Binder") else {
            let sym = node
                .child_rule("BindSymbol")
                .map(|b| b.collect_text().trim().to_owned());
            if matches!(sym.as_deref(), Some("=>") | Some("->")) {
                cur = node.child_rule("TypeExpr");
                continue;
            }
            break;
        };
        let Some(pi) = b.children.iter().find(|c| !c.is_token) else {
            break;
        };
        match pi.kind.as_str() {
            "DefaultImplicitPi" => {
                let default_src = pi
                    .child_rule("SimpleExpr")
                    .map(|se| se.collect_text().trim().to_owned())
                    .unwrap_or_default();
                if let Some(pbl) = pi.child_rule("PiBindListName") {
                    for bn in pbl.child_rules("BinderName") {
                        let name = bn.collect_text().trim().to_owned();
                        if name != "_" {
                            out.push((name, ImplicitKind::Default(default_src.clone())));
                        }
                    }
                }
                cur = pi
                    .child_rule("TypeExpr")
                    .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"));
            }
            "ImplicitPi" | "AutoImplicitPi" => {
                let kind = if pi.kind == "AutoImplicitPi" {
                    ImplicitKind::Auto
                } else {
                    ImplicitKind::Plain
                };
                if let Some(pbl) = pi.child_rule("PiBindListName") {
                    for bn in pbl.child_rules("BinderName") {
                        let name = bn.collect_text().trim().to_owned();
                        if name != "_" {
                            out.push((name, kind.clone()));
                        }
                    }
                }
                cur = pi
                    .child_rule("TypeExpr")
                    .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"));
            }
            "ExplicitPi" | "Forall" => {
                cur = pi
                    .child_rule("TypeExpr")
                    .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"));
            }
            _ => break,
        }
    }
    out
}

/// Whether an implicit binder `(_name, quantity, dom)` is eligible to be passed at run time.
pub(super) fn is_eligible_implicit(_name: Option<&str>, quantity: Quantity, dom: &Ty) -> bool {
    quantity != Quantity::Zero && !is_kind(dom) && !is_equality(dom)
}

/// Extract all eligible runtime implicit parameters of `ty` in type order.
pub(super) fn extract_fn_implicits(
    ty: &Ty,
    kinds: &[(String, ImplicitKind)],
) -> Vec<ImplicitParam> {
    let mut out = Vec::new();
    let mut kind_idx = 0usize;
    let mut auto_idx = 0usize;
    let mut cur = ty;
    while let Ty::Pi {
        name,
        implicit,
        quantity,
        dom,
        cod,
    } = cur
    {
        if *implicit {
            let kind = if let Some(n) = name.as_deref() {
                if let Some(pos) = kinds[kind_idx..].iter().position(|(kn, _)| kn == n) {
                    kind_idx += pos + 1;
                    kinds[kind_idx - 1].1.clone()
                } else {
                    ImplicitKind::Plain
                }
            } else {
                ImplicitKind::Auto
            };
            if is_eligible_implicit(name.as_deref(), *quantity, dom) {
                let param_name = match name {
                    Some(n) => n.clone(),
                    None => {
                        let s = format!("%auto_{auto_idx}");
                        auto_idx += 1;
                        s
                    }
                };
                out.push(ImplicitParam {
                    name: param_name,
                    ty: (**dom).clone(),
                    kind,
                });
            }
        }
        cur = cod;
    }
    out
}

/// Shift all byte offsets inside `node` by `shift` so `Decisions` keys stay disjoint.
pub(super) fn shift_cst_spans(node: &mut CstNode, shift: usize) {
    node.span.start.offset += shift;
    node.span.end.offset += shift;
    for c in &mut node.children {
        shift_cst_spans(c, shift);
    }
}

/// Parse a `default` expression snippet into a synthetic shifted `TypeExpr` CST node.
pub(super) fn parse_default_expr(src: &str, shift: usize) -> Option<CstNode> {
    let wrapped = format!("module M\n_def = {src}\n");
    let root = parse(&wrapped).ok()?;
    let mut te = root
        .find_first("Definition")?
        .child_rule("ClauseAt")?
        .child_rule("ParseRHS")?
        .child_rule("TypeExpr")?
        .clone();
    shift_cst_spans(&mut te, shift);
    Some(te)
}

/// Collect free variables of `ty` that appear in `imp_map` -> caller implicit indices.
fn ty_implicit_deps(ty: &Ty, imp_map: &BTreeMap<String, usize>) -> Vec<usize> {
    let mut vars = Vec::new();
    ty.free_vars(&mut vars);
    let mut deps = BTreeSet::new();
    for v in vars {
        if let Some(&idx) = imp_map.get(&v) {
            deps.insert(idx);
        }
    }
    deps.into_iter().collect()
}

/// Explicit parameter types and return type of `ty`.
fn explicit_param_types_and_ret(ty: &Ty) -> (Vec<Ty>, Ty) {
    let mut params = Vec::new();
    let mut cur = ty;
    while let Ty::Pi {
        implicit, dom, cod, ..
    } = cur
    {
        if !*implicit {
            params.push((**dom).clone());
        }
        cur = cod;
    }
    (params, cur.clone())
}

/// Collect pattern variable names inside a pattern CST node (excluding `_`).
fn pat_vars(node: &CstNode, fixities: &super::tables::FixityMap, out: &mut Vec<String>) {
    match node.kind.as_str() {
        "Name" => {
            let raw = clean_idr_name(node);
            if !raw.contains('.') && !raw.starts_with(|c: char| c.is_uppercase()) && raw != "_" {
                out.push(raw);
            }
        }
        "UserName" => {
            let raw = node.collect_text().trim().to_owned();
            if raw != "_" && !raw.starts_with(|c: char| c.is_uppercase()) {
                out.push(raw);
            }
        }
        "BraceArgs" => {}
        _ => {
            let _ = fixities;
            for c in &node.children {
                pat_vars(c, fixities, out);
            }
        }
    }
}

fn brace_pattern_is_nonvar(p: &CstNode) -> bool {
    let text = p.collect_text();
    let text = text.trim();
    if text == "_" {
        return false;
    }
    let vars = erased::variables(p);
    !(vars.len() == 1 && vars[0] == text)
}

/// Known single-file builtins whose arg 0 is erased (`0`-multiplicity or `Type`).
fn is_builtin_arg_erased(name: &str, arg_pos: usize) -> bool {
    arg_pos == 0
        && matches!(
            name,
            "cong"
                | "the"
                | "void"
                | "absurdity"
                | "irrelevantEq"
                | "assert_smaller"
                | "coerceEq"
                | "weakenNNeutral"
                | "believe_me"
                | "prim__believe_me"
                | "prim__crash"
        )
}

#[derive(Clone)]
struct WalkScope {
    /// Source identifier -> `Some(imp_idx)` if directly aliasing caller's implicit, `None` if shadowed.
    aliases: BTreeMap<String, Option<usize>>,
    /// Source variable -> caller implicit indices mentioned in its type / pattern.
    var_deps: BTreeMap<String, BTreeSet<usize>>,
}

impl WalkScope {
    fn shadow(&mut self, names: &[String]) {
        for n in names {
            self.aliases.insert(n.clone(), None);
            self.var_deps.remove(n);
        }
    }

    fn bind_with_deps(&mut self, names: &[String], deps: &BTreeSet<usize>) {
        for n in names {
            self.aliases.insert(n.clone(), None);
            if deps.is_empty() {
                self.var_deps.remove(n);
            } else {
                self.var_deps.insert(n.clone(), deps.clone());
            }
        }
    }
}

struct Analyzer<'a> {
    tables: &'a Tables,
    file_modules: &'a BTreeSet<ModulePath>,
    cur_ns: &'a ModulePath,
    imports: &'a super::ImportScope,
    local_syms: &'a BTreeMap<String, String>,
    imp_map: BTreeMap<String, usize>,
    return_deps: Vec<usize>,
    direct: Vec<bool>,
    calls: Vec<ImplicitCallEdge>,
}

impl<'a> Analyzer<'a> {
    fn resolve_target(&self, raw: &str) -> (Option<String>, Option<ModulePath>, String) {
        if let Some(sym) = self.local_syms.get(raw) {
            return (Some(sym.clone()), None, raw.to_owned());
        }
        if let Some((q, name)) = split_qualified(raw) {
            let qual = ModulePath::from_dotted(q);
            for a in self.cur_ns.ancestors() {
                let p = ModulePath(a.0.iter().chain(&qual.0).cloned().collect());
                if self.file_modules.contains(&p) {
                    return (Some(qualified_symbol(&p, name)), Some(p), name.to_owned());
                }
            }
            if self.file_modules.contains(&qual) {
                return (
                    Some(qualified_symbol(&qual, name)),
                    Some(qual),
                    name.to_owned(),
                );
            }
            if let Some(m) = self.imports.qualifiers.get(q) {
                return (None, Some(m.clone()), name.to_owned());
            }
            return (None, Some(qual), name.to_owned());
        }
        for a in self.cur_ns.ancestors() {
            let sym = qualified_symbol(&a, raw);
            if self.tables.fn_types.contains_key(&sym) || self.tables.ctor_types.contains_key(&sym)
            {
                return (Some(sym), Some(a), raw.to_owned());
            }
        }
        (None, None, raw.to_owned())
    }

    /// Collect all `aliases` reads and `var_deps` dependencies appearing anywhere inside `node`.
    fn collect_expr_deps(
        &self,
        node: &CstNode,
        scope: &WalkScope,
    ) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let mut direct_reads = BTreeSet::new();
        let mut type_deps = BTreeSet::new();
        fn go(
            n: &CstNode,
            sc: &WalkScope,
            reads: &mut BTreeSet<usize>,
            tdeps: &mut BTreeSet<usize>,
        ) {
            if n.kind == "DotPat" {
                return;
            }
            if n.kind == "TypeExpr" && n.child_rule("BindSymbol").is_some() {
                return;
            }
            if n.kind == "Binder" && n.child_rule("Lam").is_none() {
                return;
            }
            if n.kind == "Name" {
                let raw = clean_idr_name(n);
                if let Some(Some(idx)) = sc.aliases.get(&raw) {
                    reads.insert(*idx);
                }
                if let Some(ds) = sc.var_deps.get(&raw) {
                    tdeps.extend(ds.iter().copied());
                }
                return;
            }
            if n.kind == "AppExpr"
                && let Some(se) = n.child_rule("SimpleExpr")
                && let Some(nm) = simple_name(se)
            {
                let raw = clean_idr_name(nm);
                if raw == "the" {
                    let args: Vec<&CstNode> = n
                        .child_rules("ArgExpr")
                        .into_iter()
                        .filter(|a| a.child_rule("SimpleExpr").is_some())
                        .collect();
                    for a in args.into_iter().skip(1) {
                        go(a, sc, reads, tdeps);
                    }
                    return;
                }
            }
            for c in &n.children {
                go(c, sc, reads, tdeps);
            }
        }
        go(node, scope, &mut direct_reads, &mut type_deps);
        (direct_reads, type_deps)
    }

    fn walk_type_expr(&mut self, te: &CstNode, scope: &WalkScope) {
        if let Some(e) = te.child_rule("Expr") {
            if te.child_rule("BindSymbol").is_some() {
                return;
            }
            self.walk_expr(e, scope);
            return;
        }
        if let Some(b) = te.child_rule("Binder")
            && let Some(lam) = b.child_rule("Lam")
        {
            self.walk_lam(lam, scope);
        }
    }

    fn walk_expr(&mut self, e: &CstNode, scope: &WalkScope) {
        if let Some(l) = e.child_rule("Let") {
            let mut cur = scope.clone();
            if let Some(nb) = l.child_rule("NonEmptyBlock") {
                for lb in nb.find_all("LetBlock") {
                    if let Some(binder) = lb.child_rule("LetBinder") {
                        if let Some(rhs) = binder.child_rules("TypeExpr").into_iter().last()
                            && !is_zero(binder)
                        {
                            self.walk_type_expr(rhs, &cur);
                        }
                        if let Some(lhs) = binder.child_rule("Expr") {
                            let mut vs = Vec::new();
                            pat_vars(lhs, &self.tables.fixities, &mut vs);
                            if let Some(rhs) = binder.child_rules("TypeExpr").into_iter().last()
                                && !is_zero(binder)
                            {
                                let (r, td) = self.collect_expr_deps(rhs, &cur);
                                let mut combined = r;
                                combined.extend(td);
                                cur.bind_with_deps(&vs, &combined);
                            } else {
                                cur.shadow(&vs);
                            }
                        }
                    } else {
                        for c in &lb.children {
                            self.walk_cst(c, &cur);
                        }
                    }
                }
            }
            if let Some(te) = l.child_rule("TypeExpr") {
                self.walk_type_expr(te, &cur);
            }
            return;
        }
        if let Some(r) = e.child_rule("Rewrite") {
            if let Some(body) = r.child_rule("TypeExpr") {
                self.walk_type_expr(body, scope);
            }
            return;
        }
        if let Some(oe) = e.child_rule("OpExpr") {
            self.walk_op_expr(oe, scope);
        }
    }

    fn walk_op_expr(&mut self, oe: &CstNode, scope: &WalkScope) {
        if let Some(oeb) = oe.child_rule("OpExprBase") {
            self.walk_op_expr_base(oeb, scope);
        }
        if let Some(lb) = oe.child_rule("LetBinder") {
            let mut cur_scope = scope.clone();
            if let Some(rhs) = lb.child_rules("TypeExpr").into_iter().last()
                && !is_zero(lb)
            {
                self.walk_type_expr(rhs, &cur_scope);
            }
            if let Some(lhs) = lb.child_rule("Expr") {
                let mut vs = Vec::new();
                pat_vars(lhs, &self.tables.fixities, &mut vs);
                if let Some(rhs) = lb.child_rules("TypeExpr").into_iter().last()
                    && !is_zero(lb)
                {
                    let (r, td) = self.collect_expr_deps(rhs, &cur_scope);
                    let mut combined = r;
                    combined.extend(td);
                    cur_scope.bind_with_deps(&vs, &combined);
                } else {
                    cur_scope.shadow(&vs);
                }
            }
            for te in oe.child_rules("TypeExpr") {
                self.walk_type_expr(te, &cur_scope);
            }
            return;
        }
        for te in oe.child_rules("TypeExpr") {
            self.walk_type_expr(te, scope);
        }
    }

    fn walk_op_expr_base(&mut self, oeb: &CstNode, scope: &WalkScope) {
        let Some(tree) = super::split_op_expr_base(oeb, &self.tables.fixities) else {
            // Walk fallback children conservatively.
            for ae in oeb.find_all("AppExpr") {
                self.walk_app_expr(ae, scope);
            }
            return;
        };
        self.walk_op_tree(&tree, scope);
    }

    fn collect_op_tree_deps(
        &self,
        tree: &OpTree<'_>,
        scope: &WalkScope,
    ) -> (BTreeSet<usize>, BTreeSet<usize>) {
        match tree {
            OpTree::Atom(n) => self.collect_expr_deps(n, scope),
            OpTree::Prefix { operand, .. } => self.collect_op_tree_deps(operand, scope),
            OpTree::BinOp { lhs, rhs, .. } => {
                let (mut r1, mut td1) = self.collect_op_tree_deps(lhs, scope);
                let (r2, td2) = self.collect_op_tree_deps(rhs, scope);
                r1.extend(r2);
                td1.extend(td2);
                (r1, td1)
            }
        }
    }

    fn walk_op_tree(&mut self, tree: &OpTree<'_>, scope: &WalkScope) {
        match tree {
            OpTree::Atom(n) => self.walk_cst(n, scope),
            OpTree::Prefix { operand, .. } => self.walk_op_tree(operand, scope),
            OpTree::BinOp { op, lhs, rhs, .. } => {
                self.walk_op_tree(lhs, scope);
                self.walk_op_tree(rhs, scope);
                let (target_exact, target_qual, target_name) = self.resolve_target(op);
                let mut raw_arg_reads = Vec::new();
                let mut arg_type_deps = Vec::new();
                for (pos, side) in [lhs.as_ref(), rhs.as_ref()].into_iter().enumerate() {
                    let (r, td) = self.collect_op_tree_deps(side, scope);
                    if !r.is_empty() {
                        raw_arg_reads.push((pos, r.iter().copied().collect()));
                    }
                    let mut combined = r;
                    combined.extend(td);
                    arg_type_deps.push(combined.into_iter().collect());
                }
                self.calls.push(ImplicitCallEdge {
                    target_exact,
                    target_qual,
                    target_name,
                    target_imports: self.imports.unqualified.clone(),
                    named_deps: Vec::new(),
                    raw_arg_reads,
                    arg_type_deps,
                    wild_positions: Vec::new(),
                    return_deps: self.return_deps.clone(),
                });
            }
        }
    }

    fn walk_cst(&mut self, node: &CstNode, scope: &WalkScope) {
        match node.kind.as_str() {
            "TypeExpr" => self.walk_type_expr(node, scope),
            "Expr" => self.walk_expr(node, scope),
            "OpExpr" => self.walk_op_expr(node, scope),
            "OpExprBase" => self.walk_op_expr_base(node, scope),
            "AppExpr" => self.walk_app_expr(node, scope),
            "SimpleExpr" => self.walk_simple_expr(node, scope),
            "SimplerExpr" => self.walk_simpler_expr(node, scope),
            _ => {
                for c in &node.children {
                    self.walk_cst(c, scope);
                }
            }
        }
    }

    fn walk_lam(&mut self, lam: &CstNode, scope: &WalkScope) {
        let mut inner = scope.clone();
        for arg in lam.child_rules("LamArg") {
            let mut vs = Vec::new();
            pat_vars(arg, &self.tables.fixities, &mut vs);
            inner.shadow(&vs);
        }
        for c in &lam.children {
            if c.kind == "TypeExpr" || c.kind == "Expr" {
                self.walk_cst(c, &inner);
            }
        }
    }

    fn walk_app_expr(&mut self, ae: &CstNode, scope: &WalkScope) {
        if let Some(c) = ae.child_rule("Case") {
            let mut scrut_deps = BTreeSet::new();
            if let Some(e) = c.child_rule("Expr") {
                self.walk_expr(e, scope);
                let (r, td) = self.collect_expr_deps(e, scope);
                scrut_deps.extend(r);
                scrut_deps.extend(td);
            }
            if let Some(blk) = c.child_rule("Block") {
                for alt in blk.find_all("CaseAlt") {
                    let mut inner = scope.clone();
                    if let Some(p) = alt.child_rule("OpExpr") {
                        let mut vs = Vec::new();
                        pat_vars(p, &self.tables.fixities, &mut vs);
                        inner.bind_with_deps(&vs, &scrut_deps);
                    }
                    if let Some(te) = alt
                        .child_rule("CaseRHS")
                        .and_then(|r| r.child_rule("TypeExpr"))
                    {
                        self.walk_type_expr(te, &inner);
                    }
                }
            }
            return;
        }
        if let Some(db) = ae.child_rule("DoBlock") {
            let mut cur = scope.clone();
            for act in db.find_all("DoAct") {
                if let Some(te) = act.child_rule("TypeExpr") {
                    self.walk_type_expr(te, &cur);
                    if let Some(p) = act
                        .child_rule("SimpleExpr")
                        .or_else(|| act.child_rule("Expr"))
                    {
                        let (r, td) = self.collect_expr_deps(te, &cur);
                        let mut deps = r;
                        deps.extend(td);
                        let mut vs = Vec::new();
                        pat_vars(p, &self.tables.fixities, &mut vs);
                        cur.bind_with_deps(&vs, &deps);
                    }
                } else if let Some(lb) = act.child_rule("LetBinder") {
                    if let Some(rhs) = lb.child_rules("TypeExpr").into_iter().last()
                        && !is_zero(lb)
                    {
                        self.walk_type_expr(rhs, &cur);
                    }
                    if let Some(lhs) = lb.child_rule("Expr") {
                        let mut vs = Vec::new();
                        pat_vars(lhs, &self.tables.fixities, &mut vs);
                        cur.shadow(&vs);
                    }
                }
            }
            return;
        }
        if let Some(lam) = ae.child_rule("Lam") {
            self.walk_lam(lam, scope);
            return;
        }
        if let Some(ife) = ae.child_rule("If") {
            if let Some(e) = ife.child_rule("Expr") {
                self.walk_expr(e, scope);
            }
            for te in ife.child_rules("TypeExpr") {
                self.walk_type_expr(te, scope);
            }
            return;
        }
        let Some(se) = ae.child_rule("SimpleExpr") else {
            for c in &ae.children {
                self.walk_cst(c, scope);
            }
            return;
        };
        let args = ae.child_rules("ArgExpr");
        if args.is_empty() {
            self.walk_simple_expr(se, scope);
            return;
        }
        let vals: Vec<&CstNode> = args
            .iter()
            .copied()
            .filter_map(|a| a.child_rule("SimpleExpr"))
            .collect();
        let braces: Vec<&CstNode> = args
            .iter()
            .copied()
            .filter_map(|a| a.child_rule("BraceArgs"))
            .collect();
        let bars: Vec<&CstNode> = args
            .iter()
            .copied()
            .filter(|a| a.has_token("|"))
            .filter_map(|a| a.child_rule("Expr"))
            .collect();

        if let Some(nm) = simple_name(se) {
            let raw = clean_idr_name(nm);
            // Local variable or shadowed binding?
            if scope.aliases.contains_key(&raw) || scope.var_deps.contains_key(&raw) {
                if let Some(Some(idx)) = scope.aliases.get(&raw) {
                    self.direct[*idx] = true;
                }
                for v in &vals {
                    self.walk_simple_expr(v, scope);
                }
                for b in &bars {
                    self.walk_expr(b, scope);
                }
                return;
            }
            let (target_exact, target_qual, target_name) = self.resolve_target(&raw);
            let mut named_deps = Vec::new();
            for ba in &braces {
                for na in ba.child_rules("NamedArg") {
                    let Some(sna) = na.child_rule("SimpleNamedArg") else {
                        continue;
                    };
                    let pname = sna.collect_text().trim().to_owned();
                    let deps = if let Some(te) = na.child_rule("TypeExpr") {
                        let (r, td) = self.collect_expr_deps(te, scope);
                        let mut d = r;
                        d.extend(td);
                        // Also walk sub-expressions inside `{p = expr}` unless callee param is 0-erased.
                        let is_callee_erased = target_exact
                            .as_ref()
                            .and_then(|sym| self.tables.fn_implicits.get(sym))
                            .is_some_and(|imps| !imps.iter().any(|p| p.name == pname));
                        if !is_callee_erased {
                            self.walk_type_expr(te, scope);
                        }
                        d.into_iter().collect()
                    } else if let Some(Some(idx)) = scope.aliases.get(&pname) {
                        vec![*idx]
                    } else if let Some(ds) = scope.var_deps.get(&pname) {
                        ds.iter().copied().collect()
                    } else {
                        Vec::new()
                    };
                    named_deps.push((pname, deps));
                }
            }

            let mut raw_arg_reads = Vec::new();
            let mut arg_type_deps = Vec::new();
            let mut wild_positions = Vec::new();
            for (pos, val) in vals.iter().enumerate() {
                if is_builtin_arg_erased(&raw, pos) {
                    continue;
                }
                if val.collect_text().trim() == "_" {
                    wild_positions.push(pos);
                    arg_type_deps.push(Vec::new());
                    continue;
                }
                let (r, td) = self.collect_expr_deps(val, scope);
                if !r.is_empty() {
                    raw_arg_reads.push((pos, r.iter().copied().collect()));
                }
                let mut combined = r;
                combined.extend(td);
                arg_type_deps.push(combined.into_iter().collect());
                // Check nested calls/expressions inside `val`, unless `callee`'s param `pos` is already
                // known locally to be 0-multiplicity / Type / Equal!
                let known_erased = target_exact
                    .as_ref()
                    .and_then(|sym| self.tables.fn_types.get(sym))
                    .and_then(|f| erased::explicit(&f.ty).get(pos).copied().flatten())
                    .is_some();
                if !known_erased {
                    // Only walk nested sub-expressions (if `val` itself is just `Name`, `raw_arg_reads` handles it!).
                    if simple_name(val).is_none() {
                        self.walk_simple_expr(val, scope);
                    }
                }
            }
            for b in &bars {
                self.walk_expr(b, scope);
            }
            self.calls.push(ImplicitCallEdge {
                target_exact,
                target_qual,
                target_name,
                target_imports: self.imports.unqualified.clone(),
                named_deps,
                raw_arg_reads,
                arg_type_deps,
                wild_positions,
                return_deps: self.return_deps.clone(),
            });
            return;
        }
        self.walk_simple_expr(se, scope);
        for v in vals {
            self.walk_simple_expr(v, scope);
        }
        for b in bars {
            self.walk_expr(b, scope);
        }
    }

    fn walk_simple_expr(&mut self, se: &CstNode, scope: &WalkScope) {
        if let Some(nm) = simple_name(se) {
            let raw = clean_idr_name(nm);
            if let Some(Some(idx)) = scope.aliases.get(&raw) {
                self.direct[*idx] = true;
                return;
            }
            if scope.var_deps.contains_key(&raw) {
                return;
            }
            let (target_exact, target_qual, target_name) = self.resolve_target(&raw);
            self.calls.push(ImplicitCallEdge {
                target_exact,
                target_qual,
                target_name,
                target_imports: self.imports.unqualified.clone(),
                named_deps: Vec::new(),
                raw_arg_reads: Vec::new(),
                arg_type_deps: Vec::new(),
                wild_positions: Vec::new(),
                return_deps: self.return_deps.clone(),
            });
            return;
        }
        if let Some(sre) = se.child_rule("SimplerExpr") {
            self.walk_simpler_expr(sre, scope);
        }
    }

    fn walk_simpler_expr(&mut self, sre: &CstNode, scope: &WalkScope) {
        if let Some(a) = sre.child_rule("Atom") {
            if a.collect_text().trim() == "%search" {
                for idx in scope.aliases.values().flatten() {
                    self.direct[*idx] = true;
                }
                for ds in scope.var_deps.values() {
                    for &idx in ds {
                        self.direct[idx] = true;
                    }
                }
                return;
            }
            if let Some(nm) = a.child_rule("Name") {
                let raw = clean_idr_name(nm);
                if let Some(Some(idx)) = scope.aliases.get(&raw) {
                    self.direct[*idx] = true;
                }
            }
            return;
        }
        for c in &sre.children {
            if c.kind == "DotPat" {
                continue;
            }
            self.walk_cst(c, scope);
        }
    }

    fn walk_clause(&mut self, ca: &CstNode, fn_ty: &Ty) {
        let Some(rhs) = ca.child_rule("ParseRHS") else {
            return;
        };
        let runs = rhs.child_rule("TypeExpr").is_some() || rhs.child_rule("WithStart").is_some();
        if !runs {
            return;
        }
        let mut scope = WalkScope {
            aliases: self
                .imp_map
                .iter()
                .map(|(n, idx)| (n.clone(), Some(*idx)))
                .collect(),
            var_deps: BTreeMap::new(),
        };
        let (param_tys, _) = explicit_param_types_and_ret(fn_ty);
        if let Some(lhs) = extract_clause_lhs_from_ca(ca, &self.tables.fixities) {
            let auto_indices: Vec<usize> = self
                .imp_map
                .iter()
                .filter(|(n, _)| n.starts_with("%auto_"))
                .map(|(_, idx)| *idx)
                .collect();
            let mut pos_auto = 0usize;
            let mut explicit_idx = 0usize;
            for arg in &lhs.args {
                match arg {
                    ClauseArg::Brace(ba) => {
                        if ba.collect_text().trim_start().starts_with("@{") {
                            if let Some(te) = ba.child_rule("TypeExpr") {
                                let imp_idx = auto_indices.get(pos_auto).copied();
                                pos_auto += 1;
                                if brace_pattern_is_nonvar(te) {
                                    if let Some(idx) = imp_idx {
                                        self.direct[idx] = true;
                                    }
                                    let mut vs = Vec::new();
                                    pat_vars(te, &self.tables.fixities, &mut vs);
                                    scope.shadow(&vs);
                                } else {
                                    let text = te.collect_text();
                                    let text = text.trim();
                                    if let Some(idx) = imp_idx
                                        && text != "_"
                                    {
                                        scope.aliases.insert(text.to_owned(), Some(idx));
                                    }
                                }
                            }
                            continue;
                        }
                        for na in ba.child_rules("NamedArg") {
                            let Some(sna) = na.child_rule("SimpleNamedArg") else {
                                continue;
                            };
                            let pname = sna.collect_text().trim().to_owned();
                            let imp_idx = self.imp_map.get(&pname).copied();
                            if let Some(p) = na.child_rule("TypeExpr") {
                                if brace_pattern_is_nonvar(p) {
                                    if let Some(idx) = imp_idx {
                                        self.direct[idx] = true;
                                    }
                                    let mut vs = Vec::new();
                                    pat_vars(p, &self.tables.fixities, &mut vs);
                                    scope.shadow(&vs);
                                } else {
                                    let text = p.collect_text();
                                    let text = text.trim();
                                    if let Some(idx) = imp_idx {
                                        if text == "_" {
                                            if scope.aliases.get(&pname) == Some(&Some(idx)) {
                                                scope.aliases.remove(&pname);
                                            }
                                        } else {
                                            if text != pname
                                                && scope.aliases.get(&pname) == Some(&Some(idx))
                                            {
                                                scope.aliases.remove(&pname);
                                            }
                                            scope.aliases.insert(text.to_owned(), Some(idx));
                                        }
                                    }
                                }
                            } else if let Some(idx) = imp_idx {
                                scope.aliases.insert(pname, Some(idx));
                            }
                        }
                    }
                    ClauseArg::Node(n) => {
                        let pdeps: BTreeSet<usize> = param_tys
                            .get(explicit_idx)
                            .map(|pt| ty_implicit_deps(pt, &self.imp_map).into_iter().collect())
                            .unwrap_or_default();
                        explicit_idx += 1;
                        let mut vs = Vec::new();
                        pat_vars(n, &self.tables.fixities, &mut vs);
                        scope.bind_with_deps(&vs, &pdeps);
                    }
                    ClauseArg::Infix { lhs, rhs, .. } => {
                        for side in [lhs.as_ref(), rhs.as_ref()] {
                            let pdeps: BTreeSet<usize> = param_tys
                                .get(explicit_idx)
                                .map(|pt| ty_implicit_deps(pt, &self.imp_map).into_iter().collect())
                                .unwrap_or_default();
                            explicit_idx += 1;
                            if let ClauseArg::Node(n) = side {
                                let mut vs = Vec::new();
                                pat_vars(n, &self.tables.fixities, &mut vs);
                                scope.bind_with_deps(&vs, &pdeps);
                            }
                        }
                    }
                }
            }
        }
        // Check `where` block first for non-erased local functions reading outer implicits.
        if let Some(wb) = rhs.child_rule("WhereBlock")
            && let Some(blk) = wb
                .child_rule("BlockAfter")
                .or_else(|| wb.find_first("Block"))
        {
            self.walk_where_block(blk, &mut scope);
        }
        if let Some(te) = rhs.child_rule("TypeExpr") {
            self.walk_type_expr(te, &scope);
        }
        if let Some(ws) = rhs.child_rule("WithStart") {
            for e in ws.find_all("SimpleExpr") {
                self.walk_simple_expr(e, &scope);
            }
            for inner_ca in rhs.find_all("ClauseAt") {
                self.walk_clause_with_scope(inner_ca, &scope);
            }
        }
    }

    fn walk_clause_with_scope(&mut self, ca: &CstNode, outer: &WalkScope) {
        let Some(rhs) = ca.child_rule("ParseRHS") else {
            return;
        };
        if rhs.child_rule("TypeExpr").is_none() && rhs.child_rule("WithStart").is_none() {
            return;
        }
        let mut scope = outer.clone();
        if let Some(lhs) = extract_clause_lhs_from_ca(ca, &self.tables.fixities) {
            for arg in &lhs.args {
                if let ClauseArg::Node(n) = arg {
                    let mut vs = Vec::new();
                    pat_vars(n, &self.tables.fixities, &mut vs);
                    scope.shadow(&vs);
                }
            }
        }
        if let Some(te) = rhs.child_rule("TypeExpr") {
            self.walk_type_expr(te, &scope);
        }
    }

    fn walk_where_block(&mut self, blk: &CstNode, scope: &mut WalkScope) {
        let Ok(items) = super::collect_top_decls_flattened(blk, self.cur_ns) else {
            return;
        };
        let mut zero_claims = BTreeSet::new();
        for (_, td) in &items {
            if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
                && is_zero(lc)
            {
                for nm in tyd.child_rules("Name") {
                    zero_claims.insert(clean_idr_name(nm));
                }
            }
        }
        for (_, td) in &items {
            if let Some(def) = td.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &self.tables.fixities)
            {
                scope.aliases.insert(lhs.head.clone(), None);
                if zero_claims.contains(&lhs.head) {
                    continue;
                }
                if let Some(ca) = def.child_rule("ClauseAt") {
                    let mut inner = scope.clone();
                    for arg in &lhs.args {
                        match arg {
                            ClauseArg::Node(n) => {
                                let mut vs = Vec::new();
                                pat_vars(n, &self.tables.fixities, &mut vs);
                                inner.shadow(&vs);
                            }
                            ClauseArg::Brace(ba) => {
                                for na in ba.child_rules("NamedArg") {
                                    if let Some(sna) = na.child_rule("SimpleNamedArg") {
                                        let pname = sna.collect_text().trim().to_owned();
                                        inner.aliases.insert(pname, None);
                                    }
                                    if let Some(p) = na.child_rule("TypeExpr") {
                                        let mut vs = Vec::new();
                                        pat_vars(p, &self.tables.fixities, &mut vs);
                                        inner.shadow(&vs);
                                    }
                                }
                            }
                            ClauseArg::Infix { lhs, rhs, .. } => {
                                for side in [lhs.as_ref(), rhs.as_ref()] {
                                    if let ClauseArg::Node(n) = side {
                                        let mut vs = Vec::new();
                                        pat_vars(n, &self.tables.fixities, &mut vs);
                                        inner.shadow(&vs);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(rhs) = ca.child_rule("ParseRHS") {
                        if let Some(wb) = rhs.child_rule("WhereBlock")
                            && let Some(sub) = wb
                                .child_rule("BlockAfter")
                                .or_else(|| wb.find_first("Block"))
                        {
                            self.walk_where_block(sub, &mut inner);
                        }
                        if let Some(te) = rhs.child_rule("TypeExpr") {
                            self.walk_type_expr(te, &inner);
                        }
                    }
                }
            }
        }
    }
}

/// Analyze one top-level function group in the current file.
pub(super) fn analyze_fn_clauses(
    tables: &Tables,
    file_modules: &BTreeSet<ModulePath>,
    cur_ns: &ModulePath,
    imports: &super::ImportScope,
    sym: &str,
    clauses: &[&CstNode],
    local_syms: &BTreeMap<String, String>,
) -> FnCallAnalysis {
    let Some(imps) = tables.fn_implicits.get(sym) else {
        return FnCallAnalysis::default();
    };
    if imps.is_empty() || tables.zero_fns.contains(sym) {
        return FnCallAnalysis {
            direct: vec![false; imps.len()],
            calls: Vec::new(),
        };
    }
    let fn_ty = tables
        .fn_types
        .get(sym)
        .map(|f| f.ty.clone())
        .unwrap_or(Ty::Undetermined);
    let imp_map: BTreeMap<String, usize> = imps
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), i))
        .collect();
    let (_, ret_ty) = explicit_param_types_and_ret(&fn_ty);
    let return_deps = ty_implicit_deps(&ret_ty, &imp_map);
    let mut analyzer = Analyzer {
        tables,
        file_modules,
        cur_ns,
        imports,
        local_syms,
        imp_map,
        return_deps,
        direct: vec![false; imps.len()],
        calls: Vec::new(),
    };
    for def in clauses {
        if let Some(ca) = def.child_rule("ClauseAt") {
            analyzer.walk_clause(ca, &fn_ty);
        }
    }
    FnCallAnalysis {
        direct: analyzer.direct,
        calls: analyzer.calls,
    }
}

fn resolve_edge_target(
    edge: &ImplicitCallEdge,
    t: &Tables,
    env: Option<&NameEnv>,
) -> Option<String> {
    let has_info = |sym: &str| {
        t.fn_types.contains_key(sym)
            || t.fn_implicits.contains_key(sym)
            || t.ctor_implicits.contains_key(sym)
            || t.record_ctors.contains_key(sym)
    };
    if let Some(sym) = &edge.target_exact
        && has_info(sym)
    {
        return Some(sym.clone());
    }
    if let Some(env) = env {
        let is_callable = |k: &NameKind| {
            matches!(
                k,
                NameKind::Function { .. } | NameKind::Value | NameKind::Constructor { .. }
            )
        };
        if let Some(m) = &edge.target_qual
            && let Some(n) = env.lookup_public_kind(m, &edge.target_name, is_callable)
        {
            return Some(n.symbol.clone());
        }
        for m in &edge.target_imports {
            if let Some(n) = env.lookup_public_kind(m, &edge.target_name, is_callable) {
                return Some(n.symbol.clone());
            }
        }
    }
    edge.target_exact.clone()
}

fn auto_could_use(t: &Tables, caller_ty: &Ty, callee_ty: &Ty, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    if matches!(callee_ty, Ty::Var(_) | Ty::Meta(_) | Ty::Undetermined)
        || matches!(caller_ty, Ty::Var(_) | Ty::Meta(_) | Ty::Undetermined)
    {
        return true;
    }
    if let (Some(h1), Some(h2)) = (caller_ty.head_con(), callee_ty.head_con())
        && h1.rsplit('.').next() == h2.rsplit('.').next()
    {
        return true;
    }
    let Some(head) = callee_ty.head_con() else {
        return false;
    };
    let data = t.data_defs.get(head).or_else(|| {
        let short = head.rsplit('.').next().unwrap_or(head);
        t.data_defs
            .values()
            .find(|d| d.name.rsplit('.').next() == Some(short))
    });
    let Some(data) = data else {
        return false;
    };
    data.ctors.iter().any(|c| {
        c.arg_tys
            .iter()
            .any(|arg| auto_could_use(t, caller_ty, arg, depth + 1))
    })
}

/// Propagate needed-implicit dependencies to a global fixpoint across `t` (imported + local).
pub(super) fn solve_needed_implicits(
    t: &mut Tables,
    analyses: &BTreeMap<String, FnCallAnalysis>,
    env: Option<&NameEnv>,
) {
    let mut needed: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    for (sym, imps) in &t.fn_implicits {
        let mut mask = vec![false; imps.len()];
        if let Some(existing) = t.fn_needed_implicits.get(sym) {
            for (dst, src) in mask.iter_mut().zip(existing) {
                *dst |= *src;
            }
        }
        if let Some(a) = analyses.get(sym) {
            for (dst, src) in mask.iter_mut().zip(&a.direct) {
                *dst |= *src;
            }
        }
        needed.insert(sym.clone(), mask);
    }

    // Precompute for each function its explicit param implicit deps, total explicit arity,
    // and which explicit param positions mention each implicit param name.
    let mut callee_param_deps: BTreeMap<String, Vec<(Vec<usize>, bool)>> = BTreeMap::new();
    let mut fn_param_deps: BTreeMap<String, Vec<Vec<usize>>> = BTreeMap::new();
    let mut fn_explicit_arity: BTreeMap<String, usize> = BTreeMap::new();
    for (sym, imps) in &t.fn_implicits {
        let Some(ft) = t.fn_types.get(sym) else {
            continue;
        };
        let (eparams, ret) = explicit_param_types_and_ret(&ft.ty);
        let imp_map: BTreeMap<String, usize> = imps
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), i))
            .collect();
        let ret_deps = ty_implicit_deps(&ret, &imp_map);
        let mut per_imp = vec![(Vec::new(), false); imps.len()];
        let mut per_param = Vec::with_capacity(eparams.len());
        for (pos, pt) in eparams.iter().enumerate() {
            let deps = ty_implicit_deps(pt, &imp_map);
            for &idx in &deps {
                per_imp[idx].0.push(pos);
            }
            per_param.push(deps);
        }
        for idx in ret_deps {
            per_imp[idx].1 = true;
        }
        fn_explicit_arity.insert(sym.clone(), eparams.len());
        fn_param_deps.insert(sym.clone(), per_param);
        callee_param_deps.insert(sym.clone(), per_imp);
    }

    loop {
        let mut changed = false;
        for (caller_sym, analysis) in analyses {
            if t.zero_fns.contains(caller_sym) {
                continue;
            }
            let Some(caller_len) = needed.get(caller_sym).map(Vec::len) else {
                continue;
            };
            let mut to_mark = Vec::new();
            for call in &analysis.calls {
                let Some(callee_sym) = resolve_edge_target(call, t, env) else {
                    continue;
                };
                if let Some(ft) = t.fn_types.get(&callee_sym) {
                    let e_erased = erased::explicit(&ft.ty);
                    for (pos, idxs) in &call.raw_arg_reads {
                        let is_erased = e_erased.get(*pos).copied().flatten().is_some();
                        if !is_erased {
                            to_mark.extend(idxs.iter().copied());
                        }
                    }
                    for &wpos in &call.wild_positions {
                        let is_erased = e_erased.get(wpos).copied().flatten().is_some();
                        if !is_erased {
                            for deps in &call.arg_type_deps {
                                to_mark.extend(deps.iter().copied());
                            }
                            to_mark.extend(call.return_deps.iter().copied());
                        }
                    }
                } else {
                    // Callee type unavailable (skipped stdlib module): direct raw arg reads may run.
                    for (pos, idxs) in &call.raw_arg_reads {
                        if !is_builtin_arg_erased(&call.target_name, *pos) {
                            to_mark.extend(idxs.iter().copied());
                        }
                    }
                }
                let rec_imps: Option<Vec<ImplicitParam>> =
                    t.record_ctors.get(&callee_sym).and_then(|rn| {
                        t.records.get(rn).map(|r| {
                            r.fields
                                .iter()
                                .zip(&r.field_metas)
                                .filter(|(_, m)| m.implicit)
                                .map(|((n, fty), m)| ImplicitParam {
                                    name: n.clone(),
                                    ty: fty.clone(),
                                    kind: if m.auto {
                                        ImplicitKind::Auto
                                    } else {
                                        ImplicitKind::Plain
                                    },
                                })
                                .collect()
                        })
                    });
                let (callee_imps, callee_needed_owned): (&[ImplicitParam], Option<Vec<bool>>) =
                    if let Some(imps) = t.fn_implicits.get(&callee_sym) {
                        (imps, None)
                    } else if let Some(cimps) = t.ctor_implicits.get(&callee_sym) {
                        (cimps, Some(vec![true; cimps.len()]))
                    } else if let Some(ref rimps) = rec_imps {
                        (rimps, Some(vec![true; rimps.len()]))
                    } else {
                        continue;
                    };
                let callee_needed: &[bool] = match callee_needed_owned {
                    Some(ref v) => v,
                    None => match needed.get(&callee_sym) {
                        Some(v) => v,
                        None => continue,
                    },
                };
                let c_deps = callee_param_deps.get(&callee_sym);
                let caller_imps = t.fn_implicits.get(caller_sym);
                for (j, imp) in callee_imps.iter().enumerate() {
                    if !callee_needed.get(j).copied().unwrap_or(false) {
                        continue;
                    }
                    if let Some((_, deps)) = call.named_deps.iter().find(|(n, _)| n == &imp.name) {
                        to_mark.extend(deps.iter().copied());
                    } else {
                        if let Some(per_imp) = c_deps.and_then(|v| v.get(j)) {
                            for &pos in &per_imp.0 {
                                if let Some(deps) = call.arg_type_deps.get(pos) {
                                    to_mark.extend(deps.iter().copied());
                                } else if let Some(c_params) = fn_param_deps.get(caller_sym) {
                                    let k = call.arg_type_deps.len();
                                    let m =
                                        fn_explicit_arity.get(&callee_sym).copied().unwrap_or(0);
                                    if pos >= k && c_params.len() >= m {
                                        let caller_pos = (c_params.len() - m) + pos;
                                        if let Some(deps) = c_params.get(caller_pos) {
                                            to_mark.extend(deps.iter().copied());
                                        }
                                    } else {
                                        for deps in c_params {
                                            to_mark.extend(deps.iter().copied());
                                        }
                                        to_mark.extend(call.return_deps.iter().copied());
                                    }
                                }
                            }
                            if per_imp.1 {
                                to_mark.extend(call.return_deps.iter().copied());
                            }
                        }
                        if imp.kind == ImplicitKind::Auto
                            && let Some(cimps) = caller_imps
                        {
                            for (cidx, cimp) in cimps.iter().enumerate() {
                                if cimp.kind == ImplicitKind::Auto
                                    || auto_could_use(t, &cimp.ty, &imp.ty, 0)
                                {
                                    to_mark.push(cidx);
                                }
                            }
                        }
                    }
                }
            }
            let mask = needed.get_mut(caller_sym).unwrap();
            for idx in to_mark {
                if idx < caller_len && !mask[idx] {
                    mask[idx] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    t.fn_needed_implicits = needed;
}

pub(super) type LocalSigInfo = (Ty, Vec<(String, ImplicitKind)>, bool);

/// Local block (`where` / `let`) needed-implicit solver for local functions.
pub(super) fn solve_local_implicits(
    tables: &Tables,
    file_modules: &BTreeSet<ModulePath>,
    cur_ns: &ModulePath,
    imports: &super::ImportScope,
    local_sigs: &BTreeMap<String, LocalSigInfo>,
    groups: &[(String, Vec<&CstNode>)],
) -> BTreeMap<String, (Vec<ImplicitParam>, Vec<bool>)> {
    let mut local_tables = tables.clone();
    let mut local_syms = BTreeMap::new();
    for (name, (ty, kinds, is_zero)) in local_sigs {
        let sym = format!("%local:{name}");
        local_syms.insert(name.clone(), sym.clone());
        local_tables
            .fn_types
            .insert(sym.clone(), super::tables::FnType::plain(ty.clone()));
        local_tables
            .fn_implicits
            .insert(sym.clone(), extract_fn_implicits(ty, kinds));
        if *is_zero {
            local_tables.zero_fns.insert(sym);
        }
    }
    let mut analyses: BTreeMap<String, FnCallAnalysis> = local_tables
        .fn_implicits
        .keys()
        .map(|sym| {
            let a = FnCallAnalysis {
                direct: local_tables
                    .fn_needed_implicits
                    .get(sym)
                    .cloned()
                    .unwrap_or_else(|| vec![false; local_tables.fn_implicits[sym].len()]),
                calls: Vec::new(),
            };
            (sym.clone(), a)
        })
        .collect();
    for (head, group) in groups {
        let Some(sym) = local_syms.get(head) else {
            continue;
        };
        let a = analyze_fn_clauses(
            &local_tables,
            file_modules,
            cur_ns,
            imports,
            sym,
            group,
            &local_syms,
        );
        analyses.insert(sym.clone(), a);
    }
    solve_needed_implicits(&mut local_tables, &analyses, None);
    let mut out = BTreeMap::new();
    for (name, sym) in local_syms {
        let imps = local_tables.fn_implicits.remove(&sym).unwrap_or_default();
        let need = local_tables
            .fn_needed_implicits
            .remove(&sym)
            .unwrap_or_default();
        out.insert(name, (imps, need));
    }
    out
}

/// Extract brace args (`{n = e}`, `{n}`, `@{e}`) from a list of `ArgExpr` nodes.
pub(super) fn extract_brace_args<'a>(
    arg_nodes: &[&'a CstNode],
) -> (Vec<(String, Option<&'a CstNode>)>, Vec<&'a CstNode>) {
    let mut named = Vec::new();
    let mut positional = Vec::new();
    for an in arg_nodes {
        let Some(ba) = an.child_rule("BraceArgs") else {
            continue;
        };
        if ba.collect_text().trim_start().starts_with("@{") {
            if let Some(te) = ba.child_rule("TypeExpr") {
                positional.push(te);
            }
            continue;
        }
        for na in ba.child_rules("NamedArg") {
            let Some(sna) = na.child_rule("SimpleNamedArg") else {
                continue;
            };
            named.push((
                sna.collect_text().trim().to_owned(),
                na.child_rule("TypeExpr"),
            ));
        }
    }
    (named, positional)
}

/// Match `(lhs_args, passed_implicits)` to LHS implicit pattern CST nodes (`None` if omitted).
pub(super) fn match_lhs_implicit_pats<'a>(
    lhs: &'a super::ClauseLhs<'a>,
    passed: &[ImplicitParam],
) -> Vec<(String, Option<&'a CstNode>)> {
    let mut by_name: BTreeMap<String, Option<&'a CstNode>> = BTreeMap::new();
    let mut positional: Vec<&'a CstNode> = Vec::new();
    for arg in &lhs.args {
        let ClauseArg::Brace(ba) = arg else {
            continue;
        };
        if ba.collect_text().trim_start().starts_with("@{") {
            if let Some(te) = ba.child_rule("TypeExpr") {
                positional.push(te);
            }
            continue;
        }
        for na in ba.child_rules("NamedArg") {
            let Some(sna) = na.child_rule("SimpleNamedArg") else {
                continue;
            };
            by_name.insert(
                sna.collect_text().trim().to_owned(),
                na.child_rule("TypeExpr"),
            );
        }
    }
    let mut pos_idx = 0usize;
    passed
        .iter()
        .map(|p| {
            let pat = if let Some(found) = by_name.get(&p.name).copied().flatten() {
                Some(found)
            } else if p.kind == ImplicitKind::Auto && pos_idx < positional.len() {
                let found = positional[pos_idx];
                pos_idx += 1;
                Some(found)
            } else {
                None
            };
            (p.name.clone(), pat)
        })
        .collect()
}

/// Whether the clause LHS wrote `{name}` or `{name = ...}` (even without `TypeExpr`!).
pub(super) fn lhs_brace_map<'a>(
    lhs: &'a super::ClauseLhs<'a>,
) -> BTreeMap<String, Option<&'a CstNode>> {
    let mut by_name = BTreeMap::new();
    for arg in &lhs.args {
        let ClauseArg::Brace(ba) = arg else {
            continue;
        };
        for na in ba.child_rules("NamedArg") {
            let Some(sna) = na.child_rule("SimpleNamedArg") else {
                continue;
            };
            by_name.insert(
                sna.collect_text().trim().to_owned(),
                na.child_rule("TypeExpr"),
            );
        }
    }
    by_name
}

/// What a `Ty` parameter slot represents in `f`'s type order (`Implicit` vs `Explicit`).
#[derive(Clone, Debug)]
pub(super) enum ParamSlot {
    Implicit {
        idx: usize,
        param: ImplicitParam,
    },
    Explicit {
        idx: usize,
        name: Option<String>,
        erased: bool,
    },
}

/// Build the full ordered list of parameter slots (`Implicit` and `Explicit`) for `ty`.
pub(super) fn param_slots(ty: &Ty, imps: &[ImplicitParam]) -> Vec<ParamSlot> {
    let mut out = Vec::new();
    let mut imp_idx = 0usize;
    let mut exp_idx = 0usize;
    let mut cur = ty;
    while let Ty::Pi {
        name,
        implicit,
        quantity,
        dom,
        cod,
    } = cur
    {
        if *implicit {
            if is_eligible_implicit(name.as_deref(), *quantity, dom)
                && let Some(param) = imps.get(imp_idx)
            {
                out.push(ParamSlot::Implicit {
                    idx: imp_idx,
                    param: param.clone(),
                });
                imp_idx += 1;
            }
        } else {
            let erased = *quantity == Quantity::Zero || is_kind(dom) || is_equality(dom);
            out.push(ParamSlot::Explicit {
                idx: exp_idx,
                name: name.clone(),
                erased,
            });
            exp_idx += 1;
        }
        cur = cod;
    }
    out
}

/// Extract `FnCallAnalysis` for a `FnSig` / `Where` `LetBinder`s too if needed (helper for `FnType`).
#[allow(dead_code)]
pub(super) fn fn_sig_implicit_kinds(sig: &FnSig) -> Vec<(String, ImplicitKind)> {
    let _ = sig;
    Vec::new()
}
