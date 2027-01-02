//! The values of `_` and `%search` in expressions (ADR 0323, section 4).

use super::check::{Env, Local, Prim, builtin_ctor_type, normalize_ty};
use super::dpair::inside;
use super::number::literal;
use super::tables::Tables;
use super::{Binding, LowerCtx, Resolved, TypedExpr, make_con, unit, with_prim};
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::{bool_lit, var};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Constraint, Dict, Literal, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// `_` or `%search` at a place that the checker reached.
#[derive(Clone)]
pub(super) struct Hole {
    pub key: usize,
    pub pos: (usize, usize),
    pub search: bool,
    pub ty: Ty,
    /// What the types of the later arguments give for the value.
    pub value: Ty,
    /// Whether nothing reads the value at run time.
    pub erased: bool,
    pub env: Env,
    pub erased_locals: BTreeSet<String>,
    pub local_ids: BTreeMap<String, usize>,
    pub shown_ids: BTreeMap<String, usize>,
    pub givens: Vec<(Constraint, Option<String>)>,
}

/// What the lowering writes for a hole.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum HoleValue {
    /// Nothing reads the value.
    Empty,
    Refl,
    Dict(Dict),
    Variable(String),
    Number(Prim, Vec<u64>),
    /// The `Nat` that is the given number of `S` around a variable.
    Plus(String, u64),
    /// A constructor application (`True`, `Just 3`, `Nil`, `C x y`, ...).
    Con {
        name: String,
        args: Vec<HoleValue>,
    },
}

impl HoleValue {
    pub(super) fn collect_wilds(&self, out: &mut BTreeSet<String>) {
        match self {
            Self::Variable(x) | Self::Plus(x, _) if x.starts_with("%wild_") => {
                out.insert(x.clone());
            }
            Self::Con { args, .. } => {
                for a in args {
                    a.collect_wilds(out);
                }
            }
            _ => {}
        }
    }
}

/// The `Atom` that `n` consists of, if it is `_` or `%search`.
pub(super) fn hole_atom(n: &CstNode) -> Option<&CstNode> {
    let mut n = n;
    while let Some(next) = inside(n) {
        n = next;
    }
    n.child_rule("Atom").filter(|a| is_hole(a))
}

pub(super) fn is_hole(atom: &CstNode) -> bool {
    atom.child_rule("Underscore").is_some() || atom.collect_text().trim() == "%search"
}

pub(super) fn undecided(atom: &CstNode) -> String {
    let at = atom.span.start;
    let text = atom.collect_text();
    format!(
        "{}:{}: cannot determine the value of `{}`",
        at.line,
        at.column,
        text.trim()
    )
}

fn is_named(ty: &Ty, name: &str) -> bool {
    matches!(ty, Ty::Con(c) | Ty::Var(c) if c == name)
}

/// The number before `n`, where `n` shows it.
pub(super) fn predecessor(n: &Ty) -> Ty {
    match n {
        Ty::App(s, n) if is_named(s, "S") => (**n).clone(),
        Ty::Lit(Literal::Int(n)) if *n > 0 => Ty::Lit(Literal::Int(n - 1)),
        _ => Ty::Undetermined,
    }
}

/// The number after `n`.
pub(super) fn successor(n: &Ty) -> Ty {
    match n {
        Ty::Undetermined => Ty::Undetermined,
        Ty::Lit(Literal::Int(n)) => Ty::Lit(Literal::Int(n + 1)),
        n if is_named(n, "Z") => Ty::Lit(Literal::Int(1)),
        n => Ty::app(Ty::con("S"), n.clone()),
    }
}

/// Whether the values of `ty` are types.
pub(super) fn is_kind(ty: &Ty) -> bool {
    match ty {
        Ty::Pi { cod, .. } => is_kind(cod),
        ty => *ty == Ty::con("Type"),
    }
}

pub(super) fn is_equality(ty: &Ty) -> bool {
    let (head, _) = ty.spine();
    matches!(head, Ty::Con(c) if matches!(c.as_str(), "Equal" | "===" | "~=~"))
}

fn prim_of_ty(t: &Tables, ty: &Ty) -> Option<Prim> {
    let ty = normalize_ty(t, ty);
    match ty {
        Ty::Con(c) => Prim::named(c.rsplit('.').next().unwrap_or(&c)),
        _ => None,
    }
}

fn find_ctor_sig(t: &Tables, name: &str) -> Option<(String, Ty)> {
    if let Some(f) = t.ctor_types.get(name) {
        return Some((name.to_owned(), f.ty.clone()));
    }
    if let Some(f) = builtin_ctor_type(name) {
        return Some((name.to_owned(), f.ty));
    }
    let short = name.rsplit('.').next().unwrap_or(name);
    if let Some(f) = builtin_ctor_type(short) {
        return Some((short.to_owned(), f.ty));
    }
    t.ctor_types
        .iter()
        .find(|(sym, _)| {
            sym.strip_suffix(short)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with("__"))
        })
        .map(|(sym, f)| (sym.clone(), f.ty.clone()))
}

fn ctor_explicit_params(ty: &Ty) -> Vec<(bool, Ty)> {
    let mut out = Vec::new();
    let mut cur = ty;
    while let Ty::Pi {
        implicit,
        quantity,
        dom,
        cod,
        ..
    } = cur
    {
        if !*implicit {
            let erased = *quantity == mimoid_lang_common::types::Quantity::Zero
                || is_kind(dom)
                || is_equality(dom);
            out.push((erased, (**dom).clone()));
        }
        cur = cod;
    }
    out
}

/// The value `value` of the type `ty`, where the variables of `env` show which variables stand for
/// them in the types. Enforces non-erased (`!erased_locals`) and unshadowed (`local_ids`/`shown_ids`).
#[allow(clippy::too_many_arguments)]
pub(super) fn written_value(
    value: &Ty,
    ty: Option<Prim>,
    env: &Env,
    erased_locals: &BTreeSet<String>,
    local_ids: &BTreeMap<String, usize>,
    shown_ids: &BTreeMap<String, usize>,
    t: &Tables,
) -> Option<HoleValue> {
    if ty == Some(Prim::Nat) {
        let (mut n, mut inner) = (0, value);
        while let Ty::App(s, next) = inner
            && is_named(s, "S")
        {
            n += 1;
            inner = next;
        }
        if is_named(inner, "Z") {
            return Some(HoleValue::Number(Prim::Nat, vec![n]));
        }
        if n > 0 {
            return match written_value(inner, ty, env, erased_locals, local_ids, shown_ids, t)? {
                HoleValue::Variable(x) => Some(HoleValue::Plus(x, n)),
                HoleValue::Number(ty, words) => {
                    Some(HoleValue::Number(ty, vec![words[0].checked_add(n)?]))
                }
                _ => None,
            };
        }
    }
    match value {
        Ty::Var(v) => {
            if let Some((x, _)) = env.iter().find(|(x, local)| {
                matches!(local, Local::Dependent(_, Some(shown)) if shown == v)
                    && !erased_locals.contains(*x)
                    && shown_ids
                        .get(v)
                        .is_none_or(|orig| local_ids.get(*x) == Some(orig))
            }) {
                return Some(HoleValue::Variable(x.clone()));
            }
            None
        }
        Ty::Lit(Literal::Int(n)) => {
            let n = u64::try_from(*n).ok()?;
            Some(HoleValue::Number(ty?, vec![n]))
        }
        Ty::Con(_) | Ty::App(_, _) => {
            let (head, args) = value.spine();
            let Ty::Con(cname) = head else {
                return None;
            };
            if matches!(cname.as_str(), "True" | "False") && args.is_empty() {
                return Some(HoleValue::Con {
                    name: cname.clone(),
                    args: Vec::new(),
                });
            }
            if matches!(cname.as_str(), "Refl" | "Oh") && args.is_empty() {
                return Some(HoleValue::Con {
                    name: cname.clone(),
                    args: Vec::new(),
                });
            }
            if matches!(cname.as_str(), "::" | "Cons")
                && args.len() == 2
                && find_ctor_sig(t, cname).is_none_or(|(_, ty)| ty == Ty::Undetermined)
            {
                return Some(HoleValue::Con {
                    name: "Cons".to_owned(),
                    args: vec![
                        written_value(args[0], None, env, erased_locals, local_ids, shown_ids, t)?,
                        written_value(args[1], None, env, erased_locals, local_ids, shown_ids, t)?,
                    ],
                });
            }
            let (csym, cty) = find_ctor_sig(t, cname)?;
            let params = ctor_explicit_params(&cty);
            if args.len() != params.len() {
                return None;
            }
            let mut arg_vals = Vec::with_capacity(args.len());
            for (arg, (erased, dom)) in args.iter().zip(params) {
                if erased {
                    arg_vals.push(HoleValue::Empty);
                } else {
                    arg_vals.push(written_value(
                        arg,
                        prim_of_ty(t, &dom),
                        env,
                        erased_locals,
                        local_ids,
                        shown_ids,
                        t,
                    )?);
                }
            }
            let _ = csym;
            Some(HoleValue::Con {
                name: cname.clone(),
                args: arg_vals,
            })
        }
        _ => None,
    }
}

fn variable(atom: &CstNode, env: &BTreeMap<String, Binding>, x: &str) -> Result<TypedExpr, String> {
    match env.get(x) {
        Some(Binding::Val { var: v, is_float }) => Ok(TypedExpr {
            expr: var(v),
            is_float: *is_float,
            is_str: false,
        }),
        _ => Err(undecided(atom)),
    }
}

impl LowerCtx {
    pub(super) fn lower_hole(
        &mut self,
        atom: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<TypedExpr, String> {
        let value = self
            .decisions
            .hole(atom)
            .cloned()
            .ok_or_else(|| undecided(atom))?;
        self.lower_hole_value(atom, &value, env)
    }

    pub(super) fn lower_hole_value(
        &mut self,
        at: &CstNode,
        value: &HoleValue,
        env: &BTreeMap<String, Binding>,
    ) -> Result<TypedExpr, String> {
        Ok(match value {
            HoleValue::Empty => TypedExpr::scalar(unit()), // ADR 0307: nothing reads it
            HoleValue::Refl => {
                let tag = self.ctors.get_or_register("Refl", 0);
                TypedExpr::scalar(make_con(tag, "Refl", Vec::new()))
            }
            HoleValue::Dict(d) => TypedExpr::scalar(self.lower_dict_expr(d)),
            HoleValue::Variable(x) => variable(at, env, x)?,
            HoleValue::Plus(x, n) => {
                let x = variable(at, env, x)?.expr;
                let sum = exact::add(&mut self.fresh, x, exact::lit((*n).into()));
                with_prim(Some(Prim::Nat), TypedExpr::scalar(sum))
            }
            HoleValue::Number(ty, words) => {
                let e = match *ty {
                    Prim::Nat => exact::lit_words(false, words.clone()),
                    ty => literal(ty, false, words.clone()),
                };
                with_prim(Some(*ty), TypedExpr::scalar(e))
            }
            HoleValue::Con { name, args } => {
                if matches!(name.as_str(), "True" | "False") && args.is_empty() {
                    return Ok(TypedExpr::scalar(bool_lit(name == "True")));
                }
                let mut lowered = Vec::with_capacity(args.len());
                for a in args {
                    lowered.push(self.lower_hole_value(at, a, env)?.expr);
                }
                let (sym, tag, _arity) = match self.resolve(at, name, env) {
                    Ok(Resolved::Ctor { sym, tag, arity }) => (sym, tag, arity),
                    _ => {
                        let short = name.rsplit('.').next().unwrap_or(name);
                        if let Some((sym, tag, arity)) = self.builtin_ctor(short) {
                            (sym, tag, arity)
                        } else if let Some(c) = self
                            .tables
                            .data_defs
                            .values()
                            .flat_map(|d| &d.ctors)
                            .find(|c| c.sym == *name)
                        {
                            self.ctors
                                .register_fixed(c.sym.clone(), c.tag, lowered.len());
                            (c.sym.clone(), c.tag, lowered.len())
                        } else {
                            let tag = self.ctors.get_or_register(name, lowered.len());
                            (name.clone(), tag, lowered.len())
                        }
                    }
                };
                TypedExpr::scalar(make_con(tag, sym, lowered))
            }
        })
    }
}
