//! Functions of several clauses that return a type, such as
//!
//! ```idris
//! IntOrChar : Bool -> Type
//! IntOrChar True = Int
//! IntOrChar False = Char
//! ```
//!
//! An application of such a function reduces when its arguments decide the clause. In a clause of
//! a function with the type `(x : Bool) -> IntOrChar x -> String`, the pattern for `x` and the
//! alternatives of `case x of` decide it. While they do not, the application is kept in the type
//! of the parameter (`Local::Dependent`), and an expression that reads the parameter has the type
//! `Ty::Undetermined`.

use super::check::{Env, Local};
use super::tables::{Tables, qualified_name, simple_name};
use super::{ClauseArg, LowerCtx, clean_idr_name, extract_clause_lhs, split_qualified};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Literal, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// The head of a kept application is this and the qualified name of the function.
const TYPE_FN_PREFIX: &str = "%tfn:";

/// One clause: the patterns, as types whose variables the clause binds, and the result.
#[derive(Clone, Debug)]
pub(super) struct TypeFnClause {
    patterns: Vec<Ty>,
    result: Ty,
}

enum Match {
    Yes,
    No,
    /// The argument does not decide whether the pattern matches.
    Unknown,
}

fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn is_constructor(t: &Tables, name: &str) -> bool {
    let name = short(name);
    matches!(
        name,
        "True" | "False" | "Z" | "S" | "Nothing" | "Just" | "Left" | "Right"
    ) || t.ctor_types.keys().any(|sym| {
        sym.strip_suffix(name)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with("__") || rest.ends_with('.'))
    })
}

fn match_pattern(t: &Tables, pattern: &Ty, arg: &Ty, binds: &mut BTreeMap<String, Ty>) -> Match {
    if let Ty::Var(v) = pattern {
        binds.insert(v.clone(), arg.clone());
        return Match::Yes;
    }
    if let (Ty::Lit(Literal::Int(p)), Ty::Lit(Literal::Int(a))) = (pattern, arg) {
        return if p == a { Match::Yes } else { Match::No };
    }
    let ((head, patterns), (arg_head, args)) = (pattern.spine(), arg.spine());
    let (Ty::Con(p), Ty::Con(a)) = (head, arg_head) else {
        return Match::Unknown;
    };
    if short(p) != short(a) {
        return if is_constructor(t, p) && is_constructor(t, a) {
            Match::No
        } else {
            Match::Unknown
        };
    }
    if patterns.len() != args.len() {
        return Match::Unknown;
    }
    let mut result = Match::Yes;
    for (p, a) in patterns.iter().zip(args.iter()) {
        match match_pattern(t, p, a, binds) {
            Match::Yes => {}
            Match::No => return Match::No,
            Match::Unknown => result = Match::Unknown,
        }
    }
    result
}

/// The result of the function `name` for `args`, when they decide the clause.
fn apply_type_fn(t: &Tables, name: &str, args: &[Ty]) -> Option<Ty> {
    for clause in t.type_fns.get(name)? {
        if clause.patterns.len() != args.len() {
            return None;
        }
        let mut binds = BTreeMap::new();
        let mut outcome = Match::Yes;
        for (p, a) in clause.patterns.iter().zip(args) {
            match match_pattern(t, p, a, &mut binds) {
                Match::Yes => {}
                Match::No => {
                    outcome = Match::No;
                    break;
                }
                Match::Unknown => outcome = Match::Unknown,
            }
        }
        match outcome {
            Match::Yes => {
                let mut free = Vec::new();
                clause.result.free_vars(&mut free);
                for v in free {
                    binds.entry(v).or_insert(Ty::Undetermined);
                }
                return Some(clause.result.subst_vars(&binds));
            }
            Match::No => {}
            Match::Unknown => return None,
        }
    }
    None
}

fn type_fn_name(head: &Ty) -> Option<&str> {
    match head {
        Ty::Con(c) => c.strip_prefix(TYPE_FN_PREFIX),
        _ => None,
    }
}

fn has_type_fn(ty: &Ty) -> bool {
    match ty {
        Ty::Con(_) => type_fn_name(ty).is_some(),
        Ty::App(f, a) => has_type_fn(f) || has_type_fn(a),
        Ty::Pi { dom, cod, .. } => has_type_fn(dom) || has_type_fn(cod),
        _ => false,
    }
}

/// `ty` with the variables of `binds` replaced and its applications of type functions reduced.
/// An application that stays is kept with `keep`, and is undetermined without it. One below a
/// function type is never kept, because the binders there could capture a variable.
pub(super) fn reduce(t: &Tables, ty: &Ty, binds: &BTreeMap<String, Ty>, keep: bool) -> Ty {
    match ty {
        Ty::Var(v) => binds.get(v).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Con(_) | Ty::App(_, _) => {
            let (head, args) = ty.spine();
            let args: Vec<Ty> = args.iter().map(|a| reduce(t, a, binds, keep)).collect();
            let Some(name) = type_fn_name(head) else {
                let head = match head {
                    Ty::Con(_) => head.clone(),
                    head => reduce(t, head, binds, keep),
                };
                return Ty::apps(head, args);
            };
            match apply_type_fn(t, name, &args) {
                Some(result) => result,
                None if keep => Ty::apps(head.clone(), args),
                None => Ty::Undetermined,
            }
        }
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => {
            let mut inner = binds.clone();
            if let Some(n) = name {
                inner.remove(n);
            }
            Ty::Pi {
                name: name.clone(),
                implicit: *implicit,
                quantity: *quantity,
                dom: Box::new(reduce(t, dom, binds, false)),
                cod: Box::new(reduce(t, cod, &inner, false)),
            }
        }
        _ => ty.clone(),
    }
}

/// `ty` with `to` for each `from` in it.
pub(super) fn replace_type(ty: &Ty, from: &Ty, to: &Ty) -> Ty {
    if ty == from {
        return to.clone();
    }
    match ty {
        Ty::App(f, x) => Ty::app(replace_type(f, from, to), replace_type(x, from, to)),
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone(),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(replace_type(dom, from, to)),
            cod: Box::new(replace_type(cod, from, to)),
        },
        _ => ty.clone(),
    }
}

/// The type an expression that reads a parameter of the type `ty` has.
pub(super) fn settled(t: &Tables, ty: &Ty) -> Ty {
    if has_type_fn(ty) {
        reduce(t, ty, &BTreeMap::new(), false)
    } else {
        ty.clone()
    }
}

/// The variables below the kept applications of `ty`.
fn type_fn_vars(ty: &Ty, out: &mut Vec<String>) {
    let (head, args) = ty.spine();
    if type_fn_name(head).is_some() {
        for a in &args {
            a.free_vars(out);
        }
    } else {
        for a in &args {
            type_fn_vars(a, out);
        }
    }
}

/// In `env`, the variable `name` has the value `value`: an alternative of `case name of`.
pub(super) fn refine(t: &Tables, env: &mut Env, name: &str, value: &Ty) {
    if matches!(value, Ty::Undetermined) {
        return;
    }
    let binds = BTreeMap::from([(name.to_owned(), value.clone())]);
    for local in env.values_mut() {
        if let Local::Dependent(ty, _) = local
            && has_type_fn(ty)
        {
            *ty = reduce(t, ty, &binds, true);
        }
    }
}

impl LowerCtx {
    /// The type functions of several clauses, and the declared types that apply them.
    pub(super) fn read_type_fns(&mut self, top_decls: &[(ModulePath, &CstNode)], t: &mut Tables) {
        let mut clauses: BTreeMap<String, Option<Vec<TypeFnClause>>> = BTreeMap::new();
        for (ns, td) in top_decls {
            let Some(def) = td.child_rule("Definition") else {
                continue;
            };
            let Some(lhs) = extract_clause_lhs(def, &t.fixities) else {
                continue;
            };
            if t.type_defs
                .get(&(ns.clone(), lhs.head.clone()))
                .is_none_or(|d| d.body.is_some())
            {
                continue;
            }
            self.cur_ns = ns.clone();
            let clause = self.read_type_fn_clause(def, &lhs.args, t);
            let all = clauses
                .entry(qualified_name(ns, &lhs.head))
                .or_insert_with(|| Some(Vec::new()));
            match (all.as_mut(), clause) {
                (Some(all), Some(clause)) => all.push(clause),
                _ => *all = None,
            }
        }
        t.type_fns = clauses
            .into_iter()
            .filter_map(|(name, clauses)| Some((name, clauses?)))
            .collect();
        if t.type_fns.is_empty() {
            return;
        }
        t.keep_type_fns = true;
        for (ns, td) in top_decls {
            // The types in a `parameters` or `using` block have more binders (ADR 0062).
            if self.decl_blocks.contains_key(&td.span.start.offset) {
                continue;
            }
            if let Some(tyd) = td
                .child_rule("LocalClaim")
                .and_then(|lc| lc.child_rule("TyDecls"))
            {
                self.cur_ns = ns.clone();
                let ty = self.read_fn_type(tyd.child_rule("TypeExpr"), t).ty;
                if has_type_fn(&ty) {
                    for nm in tyd.child_rules("Name") {
                        let sym = qualified_symbol(ns, &clean_idr_name(nm));
                        t.dependent_types.insert(sym, ty.clone());
                    }
                }
            }
        }
        t.keep_type_fns = false;
    }

    fn read_type_fn_clause(
        &mut self,
        def: &CstNode,
        args: &[ClauseArg<'_>],
        t: &Tables,
    ) -> Option<TypeFnClause> {
        let rhs = def.child_rule("ClauseAt")?.child_rule("ParseRHS")?;
        if rhs.child_rule("WhereBlock").is_some() {
            return None;
        }
        let body = rhs.child_rule("TypeExpr")?;
        let mut patterns = Vec::new();
        for a in args {
            let ClauseArg::Node(n) = a else {
                return None;
            };
            patterns.push(self.pattern_type(n, t, false));
        }
        let mut bound = Vec::new();
        for p in &patterns {
            p.free_vars(&mut bound);
        }
        let bound: BTreeSet<String> = bound.into_iter().collect();
        let result = self.read_type_with(body, t, &bound);
        Some(TypeFnClause { patterns, result })
    }

    /// The head of the kept application of the type function `raw`.
    pub(super) fn type_fn_head(&self, raw: &str, t: &Tables) -> Option<Ty> {
        let name = match split_qualified(raw) {
            Some((q, name)) => qualified_name(&self.qualifier_module(q)?, name),
            None => self
                .cur_ns
                .ancestors()
                .find(|m| t.type_defs.contains_key(&(m.clone(), raw.to_owned())))
                .map(|m| qualified_name(&m, raw))?,
        };
        t.type_fns
            .contains_key(&name)
            .then(|| Ty::Con(format!("{TYPE_FN_PREFIX}{name}")))
    }

    /// A pattern as a type: a constructor applied to patterns, a variable (`_` too) or a literal.
    /// Any other pattern is undetermined. With `name_wild`, `_` gets `%wild_<offset>` so solved
    /// dependent values can refer to it (ADR 0336).
    fn pattern_type(&mut self, n: &CstNode, t: &Tables, name_wild: bool) -> Ty {
        if n.collect_text().trim() == "_" {
            let offset = n
                .find_first("Underscore")
                .map_or(n.span.start.offset, |u| u.span.start.offset);
            return if name_wild {
                Ty::var(&format!("%wild_{offset}"))
            } else {
                Ty::var("_")
            };
        }
        let next = match n.kind.as_str() {
            "ArgExpr" => n.child_rule("SimpleExpr"),
            "TypeExpr"
                if n.child_rule("Binder").is_none() && n.child_rule("TypeExpr").is_none() =>
            {
                n.child_rule("Expr")
            }
            "Expr" => n.child_rule("OpExpr"),
            "OpExpr" => n.child_rule("OpExprBase"),
            "OpExprBase" => {
                let Some(ae) = n.child_rule("AppExpr") else {
                    return Ty::Undetermined;
                };
                let Some(tail) = n.child_rule("OpTail") else {
                    return self.pattern_type(ae, t, name_wild);
                };
                if let (Some(op), Some(e)) = (tail.child_rule("IOperator"), tail.child_rule("Expr"))
                {
                    let op = op.collect_text();
                    let op = op.trim();
                    let op = op
                        .strip_prefix('`')
                        .and_then(|s| s.strip_suffix('`'))
                        .unwrap_or(op)
                        .trim();
                    let lhs = self.pattern_type(ae, t, name_wild);
                    let rhs = self.pattern_type(e, t, name_wild);
                    return Ty::apps(Ty::con(op), vec![lhs, rhs]);
                }
                return Ty::Undetermined;
            }
            "AppExpr" => {
                let args = n.child_rules("ArgExpr");
                let Some(head) = n.child_rule("SimpleExpr") else {
                    return Ty::Undetermined;
                };
                if args.iter().any(|a| a.child_rule("SimpleExpr").is_none()) {
                    return Ty::Undetermined;
                }
                let head = self.pattern_type(head, t, name_wild);
                let args = args
                    .into_iter()
                    .map(|a| self.pattern_type(a, t, name_wild))
                    .collect();
                return Ty::apps(head, args);
            }
            "SimpleExpr" if n.child_rule("PostfixProj").is_none() => n.child_rule("SimplerExpr"),
            "SimplerExpr" if n.child_rule("UserName").is_none() => n
                .child_rule("Atom")
                .or_else(|| n.child_rule("BracketedExpr")),
            "BracketedExpr" => match n.child_rules("TypeExpr")[..] {
                [only]
                    if n.child_rule("Tuple")
                        .is_none_or(|t| t.child_rule("NonEmptyTuple").is_none())
                        && ["NonEmptyTuple", "NestedDPair", "Expr", "DPairType"]
                            .iter()
                            .all(|k| n.child_rule(k).is_none())
                        && n.child_rule("IOperator").is_none() =>
                {
                    Some(only)
                }
                _ => None,
            },
            "Atom" => {
                // A name in a pattern is no definition, so nothing unfolds.
                let bound = n
                    .child_rule("Name")
                    .map(clean_idr_name)
                    .into_iter()
                    .collect();
                return self.read_type_with(n, t, &bound);
            }
            _ => None,
        };
        match next {
            Some(next) => self.pattern_type(next, t, name_wild),
            None => Ty::Undetermined,
        }
    }

    /// What a pattern shows of the value it matches, in the types that mention the value. The
    /// variables of the pattern stand for themselves, and `_` gets `%wild_<offset>`.
    pub(super) fn pattern_index(&mut self, n: &CstNode, t: &Tables) -> Ty {
        self.pattern_type(n, t, true)
    }

    /// Type-level value of an expression node (for `{n = e}` implicit arguments), keeping
    /// visible `Local::Dependent` variables and constructors/literals.
    pub(super) fn expr_type_value(&mut self, n: &CstNode, t: &Tables, env: &Env) -> Ty {
        let value = self.pattern_type(n, t, false);
        let mut vars = Vec::new();
        value.free_vars(&mut vars);
        let vars = vars
            .into_iter()
            .map(|v| {
                let repl = match env.get(&v) {
                    Some(Local::Dependent(_, Some(shown))) => Ty::var(shown),
                    _ => Ty::Undetermined,
                };
                (v, repl)
            })
            .collect();
        value.subst_vars(&vars)
    }

    /// The value a pattern gives to what it matches. What its variables hold is undetermined.
    pub(super) fn pattern_value(&mut self, n: &CstNode, t: &Tables) -> Ty {
        let value = self.pattern_type(n, t, false);
        let mut vars = Vec::new();
        value.free_vars(&mut vars);
        let vars = vars.into_iter().map(|v| (v, Ty::Undetermined)).collect();
        value.subst_vars(&vars)
    }

    /// The type `sig` of a function that applies type functions, where the arguments `args` that
    /// are values without variables (or with dependent locals in `env`) decide the applications.
    pub(super) fn applied_type(
        &mut self,
        t: &Tables,
        sig: &Ty,
        args: &[&CstNode],
        env: &Env,
    ) -> Ty {
        fn go(
            t: &Tables,
            ty: &Ty,
            mut values: std::vec::IntoIter<Ty>,
            binds: &BTreeMap<String, Ty>,
        ) -> Ty {
            let Ty::Pi {
                name,
                implicit,
                quantity,
                dom,
                cod,
            } = ty
            else {
                let reduced = reduce(t, ty, binds, false);
                if reduced == Ty::Undetermined {
                    let kept = reduce(t, ty, binds, true);
                    if kept.has_metas() {
                        fn strip_fn_prefix(ty: &Ty) -> Ty {
                            match ty {
                                Ty::Con(c) => {
                                    Ty::Con(c.strip_prefix(TYPE_FN_PREFIX).unwrap_or(c).to_owned())
                                }
                                Ty::App(f, a) => Ty::app(strip_fn_prefix(f), strip_fn_prefix(a)),
                                _ => ty.clone(),
                            }
                        }
                        return strip_fn_prefix(&kept);
                    }
                }
                return reduced;
            };
            let value = if *implicit { None } else { values.next() };
            let mut inner = binds.clone();
            if let Some(n) = name {
                inner.remove(n);
                if let Some(value) = value.filter(|v| !v.has_undetermined()) {
                    inner.insert(n.clone(), value);
                }
            }
            let applied_name = name.as_ref().filter(|n| !inner.contains_key(*n)).cloned();
            Ty::Pi {
                name: applied_name,
                implicit: *implicit,
                quantity: *quantity,
                dom: Box::new(reduce(t, dom, binds, false)),
                cod: Box::new(go(t, cod, values, &inner)),
            }
        }
        let sig = &self.dpair_args(t, sig, args);
        let values: Vec<Ty> = args
            .iter()
            .map(|a| {
                let value = self.pattern_type(a, t, false);
                let mut vars = Vec::new();
                value.free_vars(&mut vars);
                let vars = vars
                    .into_iter()
                    .map(|v| {
                        let repl = match env.get(&v) {
                            Some(Local::Dependent(_, Some(shown))) => Ty::var(shown),
                            _ => Ty::Undetermined,
                        };
                        (v, repl)
                    })
                    .collect();
                value.subst_vars(&vars)
            })
            .collect();
        go(t, sig, values.into_iter(), &BTreeMap::new())
    }

    /// The parameters of `sig` that the variables among the arguments of a clause stand for.
    pub(super) fn clause_parameters(sig: &Ty, args: &[ClauseArg<'_>]) -> BTreeMap<String, Ty> {
        let mut out = BTreeMap::new();
        let mut args = args.iter().filter(|a| !matches!(a, ClauseArg::Brace(_)));
        let mut cur = sig;
        while let Ty::Pi {
            implicit,
            name,
            cod,
            ..
        } = cur
        {
            if !*implicit {
                let Some(arg) = args.next() else { break };
                if let (ClauseArg::Node(n), Some(p)) = (arg, name)
                    && let Some(v) = clause_variable(n)
                {
                    out.insert(v, Ty::var(p));
                }
            }
            cur = cod;
        }
        out
    }

    /// `sig`, where the pairs among `args` decide the types of their second parts.
    fn dpair_args(&mut self, t: &Tables, sig: &Ty, args: &[&CstNode]) -> Ty {
        let Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } = sig
        else {
            return sig.clone();
        };
        let mut dom = (**dom).clone();
        let mut rest = args;
        if !*implicit {
            let Some((first, others)) = args.split_first() else {
                return sig.clone();
            };
            dom = self.dpair_instance(t, &dom, first);
            rest = others;
        }
        Ty::Pi {
            name: name.clone(),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(dom),
            cod: Box::new(self.dpair_args(t, cod, rest)),
        }
    }

    /// Type the parameters of a clause by `sig`, a declared type that applies type functions, and
    /// return the type of the right side when the patterns decide it.
    pub(super) fn dependent_params(
        &mut self,
        t: &Tables,
        sig: &Ty,
        args: &[ClauseArg<'_>],
        rhs: Option<&CstNode>,
        env: &mut Env,
    ) -> Option<Ty> {
        if !args.iter().any(|a| !matches!(a, ClauseArg::Brace(_)))
            && rhs.is_none_or(|r| self.dpair_parts(r).is_none())
        {
            return None;
        }
        // What the patterns give to the named parameters of `sig`.
        let mut values: BTreeMap<String, Ty> = BTreeMap::new();
        let instance = |ty: &Ty, values: &BTreeMap<String, Ty>| {
            let mut binds = values.clone();
            let mut vars = Vec::new();
            type_fn_vars(ty, &mut vars);
            for v in vars {
                binds.entry(v).or_insert(Ty::Undetermined);
            }
            reduce(t, ty, &binds, true)
        };
        let mut cur = sig;
        let mut args = args.iter().filter(|a| !matches!(a, ClauseArg::Brace(_)));
        while let Ty::Pi {
            implicit,
            name,
            dom,
            cod,
            ..
        } = cur
        {
            let mut value = Ty::Undetermined;
            if !*implicit {
                let Some(arg) = args.next() else {
                    break;
                };
                if let ClauseArg::Node(n) = arg {
                    if let Some(v) = clause_variable(n)
                        && let Some((ty, shown)) = typed_local(env, &v)
                    {
                        let ty = if has_type_fn(dom) {
                            instance(dom, &values)
                        } else {
                            ty
                        };
                        env.insert(v.clone(), Local::Dependent(ty, shown));
                        value = Ty::Var(v);
                    } else {
                        value = self.pattern_value(n, t);
                        if has_type_fn(dom) && self.dpair_parts(n).is_some() {
                            let ty = self.dpair_instance(t, &instance(dom, &values), n);
                            self.dpair_variables(&ty, n, env);
                        }
                    }
                }
            }
            if let Some(n) = name {
                values.insert(n.clone(), value);
            }
            cur = cod;
        }
        if args.next().is_some() || !has_type_fn(cur) {
            return None;
        }
        let mut result = instance(cur, &values);
        if let Some(rhs) = rhs {
            result = self.dpair_instance(t, &result, rhs);
        }
        match settled(t, &result) {
            Ty::Undetermined => None,
            ty => Some(ty),
        }
    }
}

/// The type of the variable `x`, and the variable that stands for its value in the types.
pub(super) fn typed_local(env: &Env, x: &str) -> Option<(Ty, Option<String>)> {
    match env.get(x)? {
        Local::Mono(ty) => Some((ty.clone(), None)),
        Local::Dependent(ty, shown) => Some((ty.clone(), shown.clone())),
        Local::Poly(_) => None,
    }
}

/// The variable that an argument of a clause, or the scrutinee of a `case`, consists of.
pub(super) fn clause_variable(n: &CstNode) -> Option<String> {
    let name = match n.kind.as_str() {
        "SimpleExpr" => simple_name(n)?,
        "SimplerExpr" => n.child_rule("Atom")?.child_rule("Name")?,
        "Expr" => return clause_variable(n.child_rule("OpExpr")?),
        "OpExpr" => return clause_variable(n.child_rule("OpExprBase")?),
        "OpExprBase" if n.child_rule("OpTail").is_none() => {
            return clause_variable(n.child_rule("AppExpr")?);
        }
        "AppExpr" if n.child_rule("ArgExpr").is_none() => {
            return clause_variable(n.child_rule("SimpleExpr")?);
        }
        _ => return None,
    };
    let name = clean_idr_name(name);
    name.starts_with(|c: char| c.is_lowercase()).then_some(name)
}
