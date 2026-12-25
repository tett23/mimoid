//! The values of `_` and `%search` in expressions (ADR 0323, section 4).

use super::check::{Env, Local, Prim};
use super::dpair::inside;
use super::number::literal;
use super::{Binding, LowerCtx, TypedExpr, make_con, unit, with_prim};
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::var;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Constraint, Dict, Literal, Ty};
use std::collections::BTreeMap;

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

/// The value `value` of the type `ty`, where the variables of `env` show which variables stand for
/// them in the types.
pub(super) fn written_value(value: &Ty, ty: Option<Prim>, env: &Env) -> Option<HoleValue> {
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
            return match written_value(inner, ty, env)? {
                HoleValue::Variable(x) => Some(HoleValue::Plus(x, n)),
                HoleValue::Number(ty, words) => {
                    Some(HoleValue::Number(ty, vec![words[0].checked_add(n)?]))
                }
                _ => None,
            };
        }
    }
    match value {
        Ty::Var(v) => env
            .iter()
            .find(|(_, local)| matches!(local, Local::Dependent(_, Some(shown)) if shown == v))
            .map(|(x, _)| HoleValue::Variable(x.clone())),
        Ty::Lit(Literal::Int(n)) => {
            let n = u64::try_from(*n).ok()?;
            Some(HoleValue::Number(ty?, vec![n]))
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
        Ok(match value {
            HoleValue::Empty => TypedExpr::scalar(unit()), // ADR 0307: nothing reads it
            HoleValue::Refl => {
                let tag = self.ctors.get_or_register("Refl", 0);
                TypedExpr::scalar(make_con(tag, "Refl", Vec::new()))
            }
            HoleValue::Dict(d) => TypedExpr::scalar(self.lower_dict_expr(&d)),
            HoleValue::Variable(x) => variable(atom, env, &x)?,
            HoleValue::Plus(x, n) => {
                let x = variable(atom, env, &x)?.expr;
                let sum = exact::add(&mut self.fresh, x, exact::lit(n.into()));
                with_prim(Some(Prim::Nat), TypedExpr::scalar(sum))
            }
            HoleValue::Number(ty, words) => {
                let e = match ty {
                    Prim::Nat => exact::lit_words(false, words),
                    ty => literal(ty, false, words),
                };
                with_prim(Some(ty), TypedExpr::scalar(e))
            }
        })
    }
}
