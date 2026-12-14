//! Type terms, unification and interface resolution shared by the language frontends
//! (ADR 0057).
//!
//! A frontend reads its declared types into [`Ty`], unifies the types of expressions with
//! [`unify`] over a [`Subst`] of metavariables, and resolves interface (type class)
//! constraints against a table of [`Instance`]s with [`resolve`] or [`resolve_in`]. A
//! resolved constraint is a [`Dict`]: the dictionary term that the lowering passes to a
//! constrained function. A dictionary is a constructor value whose fields are the
//! dictionaries of the interface's parents, then its methods in declaration order
//! ([`lower_dict`], [`dict_field`]).

use crate::ir::{Fresh, app, case_expr, var};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr};
use std::collections::BTreeMap;
use std::fmt;

/// The multiplicity of a binder: `0` (erased), `1` (linear) or unrestricted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quantity {
    Zero,
    One,
    Many,
}

/// A value literal inside a type (`Vect 3 Int`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Literal {
    Int(i64),
    Str(String),
}

/// A type term.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ty {
    /// A type constructor, by its qualified name.
    Con(String),
    /// A (rigid) type variable of a declaration.
    Var(String),
    /// A metavariable that unification solves.
    Meta(u32),
    App(Box<Ty>, Box<Ty>),
    /// A function type, dependent when `name` is given; `implicit` for `{x : A} -> B`.
    Pi {
        name: Option<String>,
        implicit: bool,
        quantity: Quantity,
        dom: Box<Ty>,
        cod: Box<Ty>,
    },
    /// A value literal inside a type.
    Lit(Literal),
    /// The type of an expression whose type checking was given up. It unifies with
    /// every type and solves nothing.
    Undetermined,
}

impl Ty {
    #[must_use]
    pub fn con(name: &str) -> Ty {
        Ty::Con(name.to_owned())
    }

    #[must_use]
    pub fn var(name: &str) -> Ty {
        Ty::Var(name.to_owned())
    }

    #[must_use]
    pub fn app(f: Ty, a: Ty) -> Ty {
        Ty::App(Box::new(f), Box::new(a))
    }

    #[must_use]
    pub fn apps(head: Ty, args: Vec<Ty>) -> Ty {
        args.into_iter().fold(head, Ty::app)
    }

    /// The explicit, unrestricted, non-dependent function type `a -> b`.
    #[must_use]
    pub fn arrow(a: Ty, b: Ty) -> Ty {
        Ty::Pi {
            name: None,
            implicit: false,
            quantity: Quantity::Many,
            dom: Box::new(a),
            cod: Box::new(b),
        }
    }

    /// `a1 -> ... -> an -> r`.
    #[must_use]
    pub fn arrows(args: Vec<Ty>, ret: Ty) -> Ty {
        args.into_iter().rev().fold(ret, |acc, a| Ty::arrow(a, acc))
    }

    /// The head and the arguments of a type application.
    #[must_use]
    pub fn spine(&self) -> (&Ty, Vec<&Ty>) {
        match self {
            Ty::App(f, a) => {
                let (h, mut args) = f.spine();
                args.push(a);
                (h, args)
            }
            t => (t, Vec::new()),
        }
    }

    /// The name of the head constructor, if the head is one.
    #[must_use]
    pub fn head_con(&self) -> Option<&str> {
        match self.spine().0 {
            Ty::Con(c) => Some(c),
            _ => None,
        }
    }

    /// Replace the type variables of `map`. A dependent binder hides its own name.
    #[must_use]
    pub fn subst_vars(&self, map: &BTreeMap<String, Ty>) -> Ty {
        match self {
            Ty::Var(v) => map.get(v).cloned().unwrap_or_else(|| self.clone()),
            Ty::App(f, a) => Ty::app(f.subst_vars(map), a.subst_vars(map)),
            Ty::Pi {
                name,
                implicit,
                quantity,
                dom,
                cod,
            } => {
                let dom = dom.subst_vars(map);
                let cod = match name {
                    Some(n) if map.contains_key(n) => {
                        let mut inner = map.clone();
                        inner.remove(n);
                        cod.subst_vars(&inner)
                    }
                    _ => cod.subst_vars(map),
                };
                Ty::Pi {
                    name: name.clone(),
                    implicit: *implicit,
                    quantity: *quantity,
                    dom: Box::new(dom),
                    cod: Box::new(cod),
                }
            }
            t => t.clone(),
        }
    }

    /// The free type variables, in order of first occurrence.
    pub fn free_vars(&self, out: &mut Vec<String>) {
        self.free_vars_under(&mut Vec::new(), out);
    }

    fn free_vars_under(&self, bound: &mut Vec<String>, out: &mut Vec<String>) {
        match self {
            Ty::Var(v) if !bound.contains(v) && !out.contains(v) => out.push(v.clone()),
            Ty::App(f, a) => {
                f.free_vars_under(bound, out);
                a.free_vars_under(bound, out);
            }
            Ty::Pi { name, dom, cod, .. } => {
                dom.free_vars_under(bound, out);
                if let Some(n) = name {
                    bound.push(n.clone());
                    cod.free_vars_under(bound, out);
                    bound.pop();
                } else {
                    cod.free_vars_under(bound, out);
                }
            }
            _ => {}
        }
    }

    /// Whether a metavariable `m` occurs in the type.
    #[must_use]
    pub fn has_meta(&self, m: u32) -> bool {
        match self {
            Ty::Meta(x) => *x == m,
            Ty::App(f, a) => f.has_meta(m) || a.has_meta(m),
            Ty::Pi { dom, cod, .. } => dom.has_meta(m) || cod.has_meta(m),
            _ => false,
        }
    }

    /// Whether any metavariable occurs in the type.
    #[must_use]
    pub fn has_metas(&self) -> bool {
        match self {
            Ty::Meta(_) => true,
            Ty::App(f, a) => f.has_metas() || a.has_metas(),
            Ty::Pi { dom, cod, .. } => dom.has_metas() || cod.has_metas(),
            _ => false,
        }
    }

    /// Whether `Undetermined` occurs in the type.
    #[must_use]
    pub fn has_undetermined(&self) -> bool {
        match self {
            Ty::Undetermined => true,
            Ty::App(f, a) => f.has_undetermined() || a.has_undetermined(),
            Ty::Pi { dom, cod, .. } => dom.has_undetermined() || cod.has_undetermined(),
            _ => false,
        }
    }

    /// A one-line encoding that [`Ty::decode`] reads back, for carrying types between
    /// inputs through the name tables (ADR 0052).
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.encode_into(&mut out);
        out
    }

    fn encode_into(&self, out: &mut String) {
        let name = |out: &mut String, n: &str| {
            out.push_str(&format!("{}:{n}", n.len()));
        };
        match self {
            Ty::Con(c) => {
                out.push('C');
                name(out, c);
            }
            Ty::Var(v) => {
                out.push('V');
                name(out, v);
            }
            Ty::Meta(m) => out.push_str(&format!("M{m};")),
            Ty::App(f, a) => {
                out.push('A');
                f.encode_into(out);
                a.encode_into(out);
            }
            Ty::Pi {
                name: n,
                implicit,
                quantity,
                dom,
                cod,
            } => {
                out.push('P');
                out.push(if *implicit { 'i' } else { 'e' });
                out.push(match quantity {
                    Quantity::Zero => '0',
                    Quantity::One => '1',
                    Quantity::Many => 'w',
                });
                match n {
                    Some(n) => {
                        out.push('N');
                        name(out, n);
                    }
                    None => out.push('_'),
                }
                dom.encode_into(out);
                cod.encode_into(out);
            }
            Ty::Lit(Literal::Int(i)) => out.push_str(&format!("I{i};")),
            Ty::Lit(Literal::Str(s)) => {
                out.push('S');
                name(out, s);
            }
            Ty::Undetermined => out.push('U'),
        }
    }

    /// Read a type written by [`Ty::encode`].
    #[must_use]
    pub fn decode(s: &str) -> Option<Ty> {
        let mut pos = 0;
        let t = decode_at(s.as_bytes(), &mut pos)?;
        (pos == s.len()).then_some(t)
    }
}

fn decode_name(b: &[u8], pos: &mut usize) -> Option<String> {
    let start = *pos;
    while *pos < b.len() && b[*pos].is_ascii_digit() {
        *pos += 1;
    }
    let len: usize = std::str::from_utf8(&b[start..*pos]).ok()?.parse().ok()?;
    if b.get(*pos) != Some(&b':') {
        return None;
    }
    *pos += 1;
    let end = pos.checked_add(len)?;
    let s = std::str::from_utf8(b.get(*pos..end)?).ok()?.to_owned();
    *pos = end;
    Some(s)
}

fn decode_number(b: &[u8], pos: &mut usize) -> Option<i64> {
    let start = *pos;
    while *pos < b.len() && b[*pos] != b';' {
        *pos += 1;
    }
    let n = std::str::from_utf8(&b[start..*pos]).ok()?.parse().ok()?;
    *pos += 1;
    Some(n)
}

fn decode_at(b: &[u8], pos: &mut usize) -> Option<Ty> {
    let tag = *b.get(*pos)?;
    *pos += 1;
    Some(match tag {
        b'C' => Ty::Con(decode_name(b, pos)?),
        b'V' => Ty::Var(decode_name(b, pos)?),
        b'M' => Ty::Meta(u32::try_from(decode_number(b, pos)?).ok()?),
        b'A' => {
            let f = decode_at(b, pos)?;
            let a = decode_at(b, pos)?;
            Ty::app(f, a)
        }
        b'P' => {
            let implicit = match *b.get(*pos)? {
                b'i' => true,
                b'e' => false,
                _ => return None,
            };
            let quantity = match *b.get(*pos + 1)? {
                b'0' => Quantity::Zero,
                b'1' => Quantity::One,
                b'w' => Quantity::Many,
                _ => return None,
            };
            *pos += 2;
            let name = match *b.get(*pos)? {
                b'N' => {
                    *pos += 1;
                    Some(decode_name(b, pos)?)
                }
                b'_' => {
                    *pos += 1;
                    None
                }
                _ => return None,
            };
            let dom = decode_at(b, pos)?;
            let cod = decode_at(b, pos)?;
            Ty::Pi {
                name,
                implicit,
                quantity,
                dom: Box::new(dom),
                cod: Box::new(cod),
            }
        }
        b'I' => Ty::Lit(Literal::Int(decode_number(b, pos)?)),
        b'S' => Ty::Lit(Literal::Str(decode_name(b, pos)?)),
        b'U' => Ty::Undetermined,
        _ => return None,
    })
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn go(t: &Ty, prec: u8, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match t {
                Ty::Con(c) => write!(f, "{c}"),
                Ty::Var(v) => write!(f, "{v}"),
                Ty::Meta(m) => write!(f, "?{m}"),
                Ty::Lit(Literal::Int(i)) => write!(f, "{i}"),
                Ty::Lit(Literal::Str(s)) => write!(f, "{s:?}"),
                Ty::Undetermined => write!(f, "_"),
                Ty::Pi {
                    name,
                    implicit,
                    dom,
                    cod,
                    ..
                } => {
                    if prec > 0 {
                        write!(f, "(")?;
                    }
                    match (name, implicit) {
                        (Some(n), true) => {
                            write!(f, "{{{n} : ")?;
                            go(dom, 0, f)?;
                            write!(f, "}}")?;
                        }
                        (None, true) => {
                            write!(f, "{{")?;
                            go(dom, 0, f)?;
                            write!(f, "}}")?;
                        }
                        (Some(n), false) => {
                            write!(f, "({n} : ")?;
                            go(dom, 0, f)?;
                            write!(f, ")")?;
                        }
                        (None, false) => go(dom, 1, f)?,
                    }
                    write!(f, " -> ")?;
                    go(cod, 0, f)?;
                    if prec > 0 {
                        write!(f, ")")?;
                    }
                    Ok(())
                }
                Ty::App(..) => {
                    let (h, args) = t.spine();
                    if prec > 1 {
                        write!(f, "(")?;
                    }
                    go(h, 2, f)?;
                    for a in args {
                        write!(f, " ")?;
                        go(a, 2, f)?;
                    }
                    if prec > 1 {
                        write!(f, ")")?;
                    }
                    Ok(())
                }
            }
        }
        go(self, 0, f)
    }
}

/// A substitution of metavariables, and the supply of fresh ones.
#[derive(Clone, Debug, Default)]
pub struct Subst {
    map: BTreeMap<u32, Ty>,
    next: u32,
}

impl Subst {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A fresh metavariable.
    pub fn fresh(&mut self) -> Ty {
        let m = self.next;
        self.next += 1;
        Ty::Meta(m)
    }

    /// The type a metavariable is solved to, if it is.
    #[must_use]
    pub fn get(&self, m: u32) -> Option<&Ty> {
        self.map.get(&m)
    }

    /// Follow solved metavariables at the head of `t`.
    #[must_use]
    pub fn shallow(&self, t: &Ty) -> Ty {
        let mut cur = t.clone();
        while let Ty::Meta(m) = cur {
            match self.map.get(&m) {
                Some(s) => cur = s.clone(),
                None => break,
            }
        }
        cur
    }

    /// `t` with every solved metavariable replaced, deeply.
    #[must_use]
    pub fn apply(&self, t: &Ty) -> Ty {
        match self.shallow(t) {
            Ty::App(f, a) => Ty::app(self.apply(&f), self.apply(&a)),
            Ty::Pi {
                name,
                implicit,
                quantity,
                dom,
                cod,
            } => Ty::Pi {
                name,
                implicit,
                quantity,
                dom: Box::new(self.apply(&dom)),
                cod: Box::new(self.apply(&cod)),
            },
            other => other,
        }
    }

    fn bind(&mut self, m: u32, t: Ty) -> Result<(), String> {
        let t = self.apply(&t);
        if t == Ty::Meta(m) {
            return Ok(());
        }
        if t.has_meta(m) {
            return Err(format!("occurs check: `?{m}` occurs in `{t}`"));
        }
        self.map.insert(m, t);
        Ok(())
    }
}

/// Unify `a` with `b`, extending `s`. `Undetermined` unifies with everything and solves
/// nothing; a metavariable is not bound to a type containing itself (the occurs check).
/// On failure `s` may hold the bindings made before the failing pair.
pub fn unify(s: &mut Subst, a: &Ty, b: &Ty) -> Result<(), String> {
    let a = s.shallow(a);
    let b = s.shallow(b);
    match (&a, &b) {
        (Ty::Undetermined, _) | (_, Ty::Undetermined) => Ok(()),
        (Ty::Meta(x), Ty::Meta(y)) if x == y => Ok(()),
        (Ty::Meta(x), t) | (t, Ty::Meta(x)) => s.bind(*x, t.clone()),
        (Ty::Con(x), Ty::Con(y)) if x == y => Ok(()),
        (Ty::Var(x), Ty::Var(y)) if x == y => Ok(()),
        (Ty::Lit(x), Ty::Lit(y)) if x == y => Ok(()),
        (Ty::App(f1, a1), Ty::App(f2, a2)) => {
            unify(s, f1, f2)?;
            unify(s, a1, a2)
        }
        (
            Ty::Pi {
                name: n1,
                dom: d1,
                cod: c1,
                ..
            },
            Ty::Pi {
                name: n2,
                dom: d2,
                cod: c2,
                ..
            },
        ) => {
            unify(s, d1, d2)?;
            let c2 = match (n1, n2) {
                (Some(x), Some(y)) if x != y => {
                    c2.subst_vars(&BTreeMap::from([(y.clone(), Ty::Var(x.clone()))]))
                }
                _ => (**c2).clone(),
            };
            unify(s, c1, &c2)
        }
        _ => Err(format!(
            "cannot unify `{}` with `{}`",
            s.apply(&a),
            s.apply(&b)
        )),
    }
}

/// An interface constraint `I t1 ... tn`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constraint {
    pub iface: String,
    pub args: Vec<Ty>,
}

impl fmt::Display for Constraint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.iface)?;
        for a in &self.args {
            match a {
                Ty::App(..) | Ty::Pi { .. } => write!(f, " ({a})")?,
                _ => write!(f, " {a}")?,
            }
        }
        Ok(())
    }
}

/// An interface: its parameters, its parent constraints (over the parameters) and its
/// methods with their types (over the parameters).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub params: Vec<String>,
    pub supers: Vec<Constraint>,
    pub methods: Vec<(String, Ty)>,
}

/// An implementation of an interface for the types `head` (over type variables), given
/// the `context` constraints. `symbol` is the function that returns the dictionary; it
/// takes the context dictionaries as arguments. A `named` implementation is never a
/// candidate of the resolution; it is used only when named (`@{name}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub iface: String,
    pub head: Vec<Ty>,
    pub context: Vec<Constraint>,
    pub symbol: String,
    pub named: Option<String>,
}

/// A dictionary term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dict {
    /// The dictionary an implementation returns, given the dictionaries of its context.
    Instance { symbol: String, args: Vec<Dict> },
    /// The dictionary argument `i` of the enclosing function.
    Param(usize),
    /// The parent dictionary in field `index` of the dictionary `of` of `iface`.
    Super {
        of: Box<Dict>,
        iface: String,
        index: usize,
    },
}

/// Why a constraint has no dictionary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// No implementation fits the (fully known) types.
    NoInstance(Constraint),
    /// The types are not known well enough to choose an implementation.
    Undetermined(Constraint),
    /// A named implementation that does not exist or does not fit.
    UnknownNamed(String),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::NoInstance(c) => write!(f, "no implementation of `{c}`"),
            ResolveError::Undetermined(c) => write!(f, "cannot determine the type for `{c}`"),
            ResolveError::UnknownNamed(n) => write!(f, "no implementation named `{n}`"),
        }
    }
}

/// Resolve `c` against the unnamed `instances`, with no dictionary arguments in scope.
pub fn resolve(instances: &[Instance], s: &Subst, c: &Constraint) -> Result<Dict, ResolveError> {
    resolve_in(instances, &BTreeMap::new(), &[], s, c)
}

/// Resolve `c`: first against the constraints `givens` that the enclosing function takes
/// as dictionary arguments (and their parents, found through `interfaces`), then against
/// the unnamed `instances`, choosing the one whose head matches the types of `c` and
/// resolving its context recursively.
pub fn resolve_in(
    instances: &[Instance],
    interfaces: &BTreeMap<String, Interface>,
    givens: &[Constraint],
    s: &Subst,
    c: &Constraint,
) -> Result<Dict, ResolveError> {
    let c = Constraint {
        iface: c.iface.clone(),
        args: c.args.iter().map(|a| s.apply(a)).collect(),
    };
    for (d, g) in expand_givens(interfaces, givens, s) {
        if g == c {
            return Ok(d);
        }
    }
    let mut stuck = false;
    let mut chosen = None;
    for inst in instances
        .iter()
        .filter(|i| i.named.is_none() && i.iface == c.iface)
    {
        match match_head(&inst.head, &c.args) {
            Match::Yes(binds) => {
                if chosen.is_none() {
                    chosen = Some((inst, binds));
                }
            }
            Match::Stuck => stuck = true,
            Match::No => {}
        }
    }
    let unknown = c.args.iter().any(|a| a.has_metas() || a.has_undetermined());
    match chosen {
        _ if stuck => Err(ResolveError::Undetermined(c)),
        Some((inst, binds)) => instantiate(instances, interfaces, givens, s, inst, &binds),
        None if unknown => Err(ResolveError::Undetermined(c)),
        None => Err(ResolveError::NoInstance(c)),
    }
}

/// Resolve `c` with the implementation named `name` (`@{name}`).
pub fn resolve_named(
    instances: &[Instance],
    interfaces: &BTreeMap<String, Interface>,
    givens: &[Constraint],
    s: &Subst,
    name: &str,
    c: &Constraint,
) -> Result<Dict, ResolveError> {
    let c = Constraint {
        iface: c.iface.clone(),
        args: c.args.iter().map(|a| s.apply(a)).collect(),
    };
    let inst = instances
        .iter()
        .find(|i| i.named.as_deref() == Some(name) && i.iface == c.iface)
        .ok_or_else(|| ResolveError::UnknownNamed(name.to_owned()))?;
    match match_head(&inst.head, &c.args) {
        Match::Yes(binds) => instantiate(instances, interfaces, givens, s, inst, &binds),
        Match::Stuck => Err(ResolveError::Undetermined(c)),
        Match::No => Err(ResolveError::NoInstance(c)),
    }
}

fn instantiate(
    instances: &[Instance],
    interfaces: &BTreeMap<String, Interface>,
    givens: &[Constraint],
    s: &Subst,
    inst: &Instance,
    binds: &BTreeMap<String, Ty>,
) -> Result<Dict, ResolveError> {
    let args = inst
        .context
        .iter()
        .map(|cc| {
            let sub = Constraint {
                iface: cc.iface.clone(),
                args: cc.args.iter().map(|a| a.subst_vars(binds)).collect(),
            };
            resolve_in(instances, interfaces, givens, s, &sub)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Dict::Instance {
        symbol: inst.symbol.clone(),
        args,
    })
}

/// The given constraints with their dictionaries, then their parents (transitively).
fn expand_givens(
    interfaces: &BTreeMap<String, Interface>,
    givens: &[Constraint],
    s: &Subst,
) -> Vec<(Dict, Constraint)> {
    let mut out: Vec<(Dict, Constraint)> = givens
        .iter()
        .enumerate()
        .map(|(i, g)| {
            (
                Dict::Param(i),
                Constraint {
                    iface: g.iface.clone(),
                    args: g.args.iter().map(|a| s.apply(a)).collect(),
                },
            )
        })
        .collect();
    let mut k = 0;
    while k < out.len() && out.len() < 256 {
        let (d, g) = out[k].clone();
        if let Some(iface) = interfaces.get(&g.iface) {
            let binds: BTreeMap<String, Ty> =
                iface.params.iter().cloned().zip(g.args.clone()).collect();
            for (index, sup) in iface.supers.iter().enumerate() {
                out.push((
                    Dict::Super {
                        of: Box::new(d.clone()),
                        iface: g.iface.clone(),
                        index,
                    },
                    Constraint {
                        iface: sup.iface.clone(),
                        args: sup.args.iter().map(|a| a.subst_vars(&binds)).collect(),
                    },
                ));
            }
        }
        k += 1;
    }
    out
}

enum Match {
    Yes(BTreeMap<String, Ty>),
    No,
    /// The types are not known well enough to decide.
    Stuck,
}

fn match_head(pats: &[Ty], tys: &[Ty]) -> Match {
    if pats.len() != tys.len() {
        return Match::No;
    }
    let mut binds = BTreeMap::new();
    let mut stuck = false;
    for (p, t) in pats.iter().zip(tys) {
        match match_ty(p, t, &mut binds) {
            Match::No => return Match::No,
            Match::Stuck => stuck = true,
            Match::Yes(_) => {}
        }
    }
    if stuck {
        Match::Stuck
    } else {
        Match::Yes(binds)
    }
}

/// One-way matching of an implementation head `p` (its variables are pattern
/// variables) against the type `t`.
fn match_ty(p: &Ty, t: &Ty, binds: &mut BTreeMap<String, Ty>) -> Match {
    let yes = || Match::Yes(BTreeMap::new());
    match (p, t) {
        (Ty::Var(v), _) => match binds.get(v) {
            Some(prev) if prev == t => yes(),
            Some(prev) if prev.has_metas() || t.has_metas() => Match::Stuck,
            Some(_) => Match::No,
            None => {
                binds.insert(v.clone(), t.clone());
                yes()
            }
        },
        (_, Ty::Meta(_) | Ty::Undetermined) => Match::Stuck,
        (Ty::Con(a), Ty::Con(b)) if a == b => yes(),
        (Ty::Lit(a), Ty::Lit(b)) if a == b => yes(),
        (Ty::App(pf, pa), Ty::App(tf, ta)) => match match_ty(pf, tf, binds) {
            Match::No => Match::No,
            Match::Stuck => match match_ty(pa, ta, binds) {
                Match::No => Match::No,
                _ => Match::Stuck,
            },
            Match::Yes(_) => match_ty(pa, ta, binds),
        },
        (
            Ty::Pi {
                dom: pd, cod: pc, ..
            },
            Ty::Pi {
                dom: td, cod: tc, ..
            },
        ) => match match_ty(pd, td, binds) {
            Match::No => Match::No,
            Match::Stuck => match match_ty(pc, tc, binds) {
                Match::No => Match::No,
                _ => Match::Stuck,
            },
            Match::Yes(_) => match_ty(pc, tc, binds),
        },
        _ => Match::No,
    }
}

/// The constructor of an interface's dictionary: its tag, symbol and number of fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictLayout {
    pub tag: u32,
    pub ctor: String,
    pub arity: usize,
}

/// The expression of a dictionary: an implementation's function applied to the context
/// dictionaries, the dictionary argument `params[i]`, or a parent dictionary taken out
/// of its child's dictionary. `layout` gives the constructor of an interface's dictionary.
pub fn lower_dict(
    d: &Dict,
    params: &[String],
    layout: &dyn Fn(&str) -> Option<DictLayout>,
    fresh: &mut Fresh,
) -> FrontendExpr {
    match d {
        Dict::Instance { symbol, args } => app(
            symbol.clone(),
            args.iter()
                .map(|a| lower_dict(a, params, layout, fresh))
                .collect(),
        ),
        Dict::Param(i) => var(params.get(*i).cloned().unwrap_or_default()),
        Dict::Super { of, iface, index } => {
            let inner = lower_dict(of, params, layout, fresh);
            match layout(iface) {
                Some(l) => dict_field(inner, &l, *index, fresh),
                None => inner,
            }
        }
    }
}

/// Field `index` of a dictionary value: a `case` on its single constructor.
pub fn dict_field(
    dict: FrontendExpr,
    layout: &DictLayout,
    index: usize,
    fresh: &mut Fresh,
) -> FrontendExpr {
    let bindings: Vec<String> = (0..layout.arity)
        .map(|i| fresh.fresh(&format!("_df{i}")))
        .collect();
    let body = bindings
        .get(index)
        .map_or_else(crate::ir::unit, |b| var(b.clone()));
    case_expr(
        dict,
        vec![FrontendAlt {
            tag: layout.tag,
            ctor_name: layout.ctor.clone(),
            bindings,
            body,
        }],
        None,
    )
}
