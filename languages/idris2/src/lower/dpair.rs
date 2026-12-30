//! The dependent pairs (ADR 0323, section 2).
//!
//! The type `(x : a ** b)` is `DPair a b'` in the checker, where `b'` is `b` with the constant
//! `%bound0` for `x`. A pair around it is `%bound1` there, and so on, so that two types that differ
//! only in the names are equal.

use super::check::{Env, Local};
use super::dependent::{clause_variable, reduce, typed_local};
use super::tables::{Tables, simple_name};
use super::{LowerCtx, Pat, Resolved, TypedExpr, clean_idr_name, make_con, unit};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

const BOUND: &str = "%bound";

pub(super) fn dpair(first: Ty, second: Ty) -> Ty {
    Ty::apps(Ty::con("DPair"), vec![first, second])
}

/// `ty`, where `f` gives the types for some of the variables and the constants, from the number of
/// pairs around them.
fn replace(ty: &Ty, depth: usize, f: &dyn Fn(&Ty, usize) -> Option<Ty>) -> Ty {
    if let Some(new) = f(ty, depth) {
        return new;
    }
    match ty {
        Ty::App(head, last) => {
            let below = match &**head {
                Ty::App(c, _) if **c == Ty::con("DPair") => depth + 1,
                _ => depth,
            };
            Ty::app(replace(head, depth, f), replace(last, below, f))
        }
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
            dom: Box::new(replace(dom, depth, f)),
            cod: Box::new(replace(cod, depth, f)),
        },
        _ => ty.clone(),
    }
}

/// The second part of `DPair a b`, where the first part has the value `value`.
pub(super) fn open(b: &Ty, value: &Ty) -> Ty {
    replace(b, 0, &|ty, depth| {
        (*ty == Ty::Con(format!("{BOUND}{depth}"))).then(|| value.clone())
    })
}

/// The second part of the type `(name ** b)`.
fn close(b: &Ty, name: &str) -> Ty {
    replace(b, 0, &|ty, depth| {
        (*ty == Ty::var(name)).then(|| Ty::Con(format!("{BOUND}{depth}")))
    })
}

/// Whether `ty` has `name` as the length of a `Vect` or the bound of a `Fin`.
fn counts(ty: &Ty, name: &str) -> bool {
    match ty {
        Ty::App(f, x) => {
            (matches!(&**f, Ty::Con(c) if c == "Vect" || c == "Fin") && **x == Ty::var(name))
                || counts(f, name)
                || counts(x, name)
        }
        Ty::Pi { dom, cod, .. } => counts(dom, name) || counts(cod, name),
        _ => false,
    }
}

/// `ty`, where a variable that is the second part of a pair is undetermined wherever it has an
/// argument, because the pair holds what the variable gives and not the variable.
pub(super) fn forget_families(ty: Ty) -> Ty {
    fn families(ty: &Ty, out: &mut Vec<Ty>) {
        match ty {
            Ty::App(f, x) => {
                if let (Ty::App(c, _), Ty::Var(_)) = (&**f, &**x)
                    && **c == Ty::con("DPair")
                {
                    out.push((**x).clone());
                }
                families(f, out);
                families(x, out);
            }
            Ty::Pi { dom, cod, .. } => {
                families(dom, out);
                families(cod, out);
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    families(&ty, &mut found);
    if found.is_empty() {
        return ty;
    }
    replace(&ty, 0, &|ty, _| {
        let (head, args) = ty.spine();
        (!args.is_empty() && found.contains(head)).then_some(Ty::Undetermined)
    })
}

/// `a` and `b` of `(a ** b)`, which is a `BracketedExpr` or a `NestedDPair`.
fn written_parts(n: &CstNode) -> Option<[&CstNode; 2]> {
    let mut parts = n
        .children
        .iter()
        .filter(|c| !c.is_token && ["TypeExpr", "Expr", "NestedDPair"].contains(&c.kind.as_str()));
    let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    n.has_token("**").then_some([a, b])
}

/// The rule below `n` that all of its text belongs to, down to a `(...)` or an application.
pub(super) fn inside(n: &CstNode) -> Option<&CstNode> {
    match n.kind.as_str() {
        "ArgExpr" | "AppExpr" if n.child_rule("ArgExpr").is_none() => n.child_rule("SimpleExpr"),
        "TypeExpr" if n.child_rule("TypeExpr").is_none() => n.child_rule("Expr"),
        "Expr" => n.child_rule("OpExpr"),
        "OpExpr" => n.child_rule("OpExprBase"),
        "OpExprBase" if n.child_rule("OpTail").is_none() => n.child_rule("AppExpr"),
        "SimpleExpr" if n.child_rule("PostfixProj").is_none() => n.child_rule("SimplerExpr"),
        "SimplerExpr" if n.child_rule("UserName").is_none() => n.child_rule("BracketedExpr"),
        "BracketedExpr" if n.children.iter().filter(|c| !c.is_token).count() <= 2 => {
            match n.child_rule("Tuple") {
                Some(t) if t.child_rule("NonEmptyTuple").is_some() => None,
                _ if written_parts(n).is_some() || n.child_rule("IOperator").is_some() => None,
                _ => n.child_rule("TypeExpr"),
            }
        }
        _ => None,
    }
}

impl LowerCtx {
    /// The parts of the pair that `n` is: `(a ** b)` or `MkDPair a b`.
    pub(super) fn dpair_parts<'n>(&mut self, n: &'n CstNode) -> Option<[&'n CstNode; 2]> {
        let mut n = n;
        loop {
            if let Some(parts) = written_parts(n) {
                return Some(parts);
            }
            if n.kind == "AppExpr"
                && let [a, b] = n.child_rules("ArgExpr")[..]
                && a.child_rule("SimpleExpr").is_some()
                && b.child_rule("SimpleExpr").is_some()
            {
                let nm = simple_name(n.child_rule("SimpleExpr")?)?;
                return self.is_mkdpair(nm).then_some([a, b]);
            }
            n = inside(n)?;
        }
    }

    fn is_mkdpair(&mut self, nm: &CstNode) -> bool {
        let raw = clean_idr_name(nm);
        raw.ends_with("MkDPair")
            && matches!(
                self.resolve(nm, &raw, &BTreeMap::new()),
                Ok(Resolved::Ctor { sym, .. }) if sym == "MkDPair"
            )
    }

    /// Whether `(x ** b)` is a type: nothing has the name `x`.
    pub(super) fn is_dpair_type(&mut self, a: &CstNode, bound: impl Fn(&str) -> bool) -> bool {
        let mut n = a;
        while let Some(next) = inside(n) {
            n = next;
        }
        let Some(nm) = n.child_rule("Atom").and_then(|a| a.child_rule("Name")) else {
            return false;
        };
        let raw = clean_idr_name(nm);
        raw.starts_with(|c: char| c.is_lowercase())
            && !bound(&raw)
            && self.resolve(nm, &raw, &BTreeMap::new()).is_err()
    }

    /// The type that `be`, with `**`, stands for where a type is read.
    pub(super) fn read_dpair(
        &mut self,
        be: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        let (name, first, rest) = if let Some(typed) = be.child_rule("DPairType") {
            let (Some(name), Some(a)) =
                (typed.child_rule("UserName"), typed.child_rule("TypeExpr"))
            else {
                return Ty::Undetermined;
            };
            let first = self.read_node_bound(a, t, depth, bound);
            let rest = typed
                .child_rule("NestedDPair")
                .or_else(|| typed.child_rules("TypeExpr").get(1).copied());
            (name.collect_text().trim().to_owned(), first, rest)
        } else {
            let Some([a, b]) = written_parts(be) else {
                return Ty::Undetermined;
            };
            (
                a.collect_text().trim().to_owned(),
                Ty::Undetermined,
                Some(b),
            )
        };
        let Some(rest) = rest else {
            return Ty::Undetermined;
        };
        let mut inner = bound.clone();
        inner.insert(name.clone());
        let second = if rest.kind == "NestedDPair" {
            self.read_dpair(rest, t, depth, &inner)
        } else {
            self.read_node_bound(rest, t, depth, &inner)
        };
        let first = match first {
            Ty::Undetermined if counts(&second, &name) => Ty::con("Nat"),
            first => first,
        };
        dpair(first, close(&second, &name))
    }

    /// The second argument `p` of `DPair a p`, a function from the first part to a type.
    pub(super) fn read_family(
        &mut self,
        p: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        let mut n = p;
        while let Some(next) = inside(n) {
            n = next;
        }
        if let Some(lam) = p.find_first("Lam")
            && lam.collect_text().trim()
                == p.collect_text()
                    .trim()
                    .trim_start_matches('(')
                    .trim_end_matches(')')
                    .trim()
            && let Some(binds) = lam.child_rule("BindList")
            && let [item] = binds.child_rules("BindItem")[..]
            && let Some(name) = item.child_rule("SimpleExpr")
            && let Some(body) = lam.child_rule("TypeExpr")
        {
            let name = name.collect_text().trim().to_owned();
            let mut inner = bound.clone();
            inner.insert(name.clone());
            let body = self.read_node_bound(body, t, depth, &inner);
            return close(&body, &name);
        }
        let bound0 = Ty::Con(format!("{BOUND}0"));
        if let Some(nm) = n.child_rule("Atom").and_then(|a| a.child_rule("Name")) {
            let raw = clean_idr_name(nm);
            if !bound.contains(&raw) {
                if t.keep_type_fns
                    && let Some(head) = self.type_fn_head(&raw, t)
                {
                    return Ty::app(head, bound0);
                }
                if let Some((canonical, def)) = self.lookup_type_def(&raw, t) {
                    let unfolded = self.unfold_type_def(&def, vec![bound0.clone()], t, depth);
                    return if unfolded == Ty::Undetermined {
                        Ty::app(Ty::Con(canonical), bound0)
                    } else {
                        unfolded
                    };
                }
            }
        }
        match self.read_node_bound(p, t, depth, bound) {
            Ty::Undetermined => Ty::Undetermined,
            var @ Ty::Var(_) => var,
            family => Ty::app(family, bound0),
        }
    }

    /// `ty`, a type that keeps the applications of type functions, where `n` has this type: the
    /// first part of a pair decides the applications in the type of the second.
    pub(super) fn dpair_instance(&mut self, t: &Tables, ty: &Ty, n: &CstNode) -> Ty {
        let (head, args) = ty.spine();
        let (Ty::Con(c), [a, b]) = (head, &args[..]) else {
            return ty.clone();
        };
        if c != "DPair" {
            return ty.clone();
        }
        let Some([x, y]) = self.dpair_parts(n) else {
            return ty.clone();
        };
        let value = self.pattern_value(x, t);
        let a = self.dpair_instance(t, a, x);
        let b = reduce(t, &open(b, &value), &BTreeMap::new(), true);
        dpair(a, self.dpair_instance(t, &b, y))
    }

    /// Give the variables of the pattern `n` the parts of the type `ty`.
    pub(super) fn dpair_variables(&mut self, ty: &Ty, n: &CstNode, env: &mut Env) {
        if let Some([x, y]) = self.dpair_parts(n) {
            let (head, args) = ty.spine();
            if let (Ty::Con(c), [a, b]) = (head, &args[..])
                && c == "DPair"
            {
                self.dpair_variables(a, x, env);
                self.dpair_variables(b, y, env);
            }
        } else if let Some(v) = clause_variable(n)
            && let Some((_, shown)) = typed_local(env, &v)
        {
            env.insert(v, Local::Dependent(ty.clone(), shown));
        }
    }

    pub(super) fn make_dpair(&mut self, a: TypedExpr, b: TypedExpr) -> TypedExpr {
        let tag = self.ctors.get_or_register("MkDPair", 2);
        TypedExpr::scalar(make_con(tag, "MkDPair", vec![a.expr, b.expr]))
    }

    pub(super) fn dpair_pat(&mut self, a: Pat, b: Pat) -> Pat {
        Pat::Con {
            ctor: "MkDPair".to_owned(),
            tag: self.ctors.get_or_register("MkDPair", 2),
            args: vec![a, b],
        }
    }

    /// `(a ** b)` at `n`, or its type, which has no value at run time.
    pub(super) fn lower_dpair(
        &mut self,
        n: &CstNode,
        env: &BTreeMap<String, super::Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        if n.child_rule("DPairType").is_some() {
            return Ok(Some(TypedExpr::scalar(unit()))); // ADR 0307: a type
        }
        let Some([a, b]) = written_parts(n) else {
            return Ok(None);
        };
        if self.is_dpair_type(a, |x| env.contains_key(x)) {
            return Ok(Some(TypedExpr::scalar(unit()))); // ADR 0307: a type
        }
        let a = match a.kind.as_str() {
            "TypeExpr" => self.lower_type_expr(a, env, scope)?,
            _ => self.lower_expr(a, env, scope)?,
        };
        let b = match b.kind.as_str() {
            "NestedDPair" => match self.lower_dpair(b, env, scope)? {
                Some(b) => b,
                None => return Ok(None),
            },
            _ => self.lower_expr(b, env, scope)?,
        };
        Ok(Some(self.make_dpair(a, b)))
    }

    pub(super) fn lower_dpair_pat(&mut self, n: &CstNode) -> Result<Option<Pat>, String> {
        let Some([a, b]) = written_parts(n) else {
            return Ok(None);
        };
        let a = self.lower_pat(a)?;
        let b = match b.kind.as_str() {
            "NestedDPair" => match self.lower_dpair_pat(b)? {
                Some(b) => b,
                None => return Ok(None),
            },
            _ => self.lower_pat(b)?,
        };
        Ok(Some(self.dpair_pat(a, b)))
    }
}
