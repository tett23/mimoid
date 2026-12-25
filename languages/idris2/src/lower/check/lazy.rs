//! The `Delay` and the `Force` that the types ask for and the program does not write (ADR 0298).
//!
//! The type of a lazy value is `Lazy t`, for `Inf t` as well: their values are the same. The
//! checker finds the type of an expression before that of its place, so it passes down the types
//! that contain `Lazy` (`wants`) and keeps the places that do not tell yet for later (`open`).

use super::{
    Decisions, LowerCtx, Prim, Tc, extent, metas_of, negated, normalize_ty, string, unify,
};
use crate::lower::{BUILTIN_OPS, OpTree, Resolved};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

const LAZY: &str = "Lazy";

/// A place in the source: the start and the end of a node.
pub(super) type Place = (usize, usize);

/// What the lowering does with the value of an expression.
#[derive(Clone, Copy, Debug)]
pub(in crate::lower) enum Implied {
    Delay,
    /// The value is of the type named here once it is computed.
    Force(Option<Prim>),
    /// The types do not tell whether the step named here is needed.
    Unknown(&'static str),
}

#[derive(Clone, Debug)]
enum Step {
    Delay,
    Force(Ty),
    Unknown(&'static str),
}

/// A place whose types do not tell yet whether it needs a step.
#[derive(Clone, Debug)]
struct Open {
    node: CstNode,
    at: Place,
    expected: Ty,
    actual: Ty,
    gadt_refined: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct LazyState {
    wants: BTreeMap<Place, Ty>,
    open: Vec<Open>,
    steps: Vec<(Place, Step)>,
}

/// The type of the lazy values of `ty`.
pub(in crate::lower) fn lazy(ty: Ty) -> Ty {
    Ty::app(Ty::con(LAZY), ty)
}

/// The type of the value of the lazy type `ty`.
pub(in crate::lower) fn inside(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::App(f, t) if **f == Ty::con(LAZY) => Some(t),
        _ => None,
    }
}

fn has_lazy(ty: &Ty) -> bool {
    match ty {
        Ty::Con(c) => c == LAZY,
        Ty::App(f, a) => has_lazy(f) || has_lazy(a),
        Ty::Pi { dom, cod, .. } => has_lazy(dom) || has_lazy(cod),
        _ => false,
    }
}

/// The node that gives the value of `node`, without the nodes and the parentheses around it.
pub(in crate::lower) fn core(node: &CstNode) -> &CstNode {
    let inner = match node.kind.as_str() {
        "TypeExpr" if node.child_rule("BindSymbol").is_none() => node.child_rule("Expr"),
        "Expr" if node.child_rule("Let").is_none() && node.child_rule("Rewrite").is_none() => {
            node.child_rule("OpExpr")
        }
        "OpExpr" => node.child_rule("OpExprBase"),
        "OpExprBase" if node.child_rule("OpTail").is_none() => node.child_rule("AppExpr"),
        "AppExpr" if node.child_rule("ArgExpr").is_none() && negated(node).is_none() => {
            node.child_rule("SimpleExpr")
        }
        "ArgExpr" => node.child_rule("SimpleExpr"),
        "SimpleExpr" if node.child_rule("PostfixProj").is_none() => node
            .child_rule("SimplerExpr")
            .and_then(|s| s.child_rule("BracketedExpr"))
            .filter(|b| {
                let other = ["IOperator", "NonEmptyTuple", "DPairType"];
                // The grammar reads the `)` of `(e)` as a tuple without more parts.
                let parts = b.child_rule("Tuple");
                !b.has_token("**")
                    && other.iter().all(|k| b.child_rule(k).is_none())
                    && parts.is_none_or(|t| t.child_rule("NonEmptyTuple").is_none())
            })
            .and_then(|b| b.child_rule("TypeExpr")),
        _ => None,
    };
    inner.map_or(node, core)
}

/// The place of the value of an operand of an operator.
pub(in crate::lower) fn operand_place(tree: &OpTree<'_>) -> Place {
    match tree {
        OpTree::Atom(n) => extent(core(n)),
        OpTree::Prefix { op, .. } => extent(op),
        OpTree::BinOp { op_node, .. } => extent(op_node),
    }
}

impl Tc {
    fn known(&self, ty: &Ty) -> Ty {
        normalize_ty(&self.t, &self.s.apply(ty))
    }

    /// Remember that the value of `node` is used as `ty`, when `ty` contains a lazy type.
    pub(super) fn want(&mut self, node: &CstNode, ty: &Ty) {
        let ty = self.known(ty);
        if !has_lazy(&ty) {
            return;
        }
        let node = core(node);
        for part in &node.children {
            if matches!(
                part.kind.as_str(),
                "Case" | "If" | "DoBlock" | "Lam" | "Let" | "Binder" | "SimplerExpr"
            ) {
                for lam in part.child_rules("Lam") {
                    self.lazy.wants.insert(extent(lam), ty.clone());
                }
                self.lazy.wants.insert(extent(part), ty.clone());
            }
        }
        self.lazy.wants.insert(extent(node), ty);
    }

    /// The type that the value of `node` is used as, when it contains a lazy type.
    pub(super) fn wanted(&self, node: &CstNode) -> Option<Ty> {
        self.wanted_at(extent(node))
    }

    fn wanted_at(&self, at: Place) -> Option<Ty> {
        self.lazy.wants.get(&at).map(|ty| self.known(ty))
    }

    /// [`Tc::wanted`] of an expression that is delayed as a whole: the type of its value.
    pub(super) fn wanted_value(&self, node: &CstNode) -> Option<Ty> {
        let ty = self.wanted(node)?;
        let ty = inside(&ty).cloned().unwrap_or(ty);
        has_lazy(&ty).then_some(ty)
    }

    /// The elements of a list in `tree` that is used as `ty` are of the type of its elements.
    pub(super) fn want_elements(&mut self, tree: &OpTree<'_>, ty: &Ty) {
        match tree {
            OpTree::Atom(n) => self.want(n, ty),
            OpTree::BinOp { op, lhs, rhs, .. } if op == "::" => {
                let list = self.known(ty);
                let list = inside(&list).unwrap_or(&list);
                if let Ty::App(_, elem) = list {
                    match &**lhs {
                        OpTree::Atom(n) => self.want(n, elem),
                        lhs if has_lazy(elem) => {
                            self.lazy.wants.insert(operand_place(lhs), (**elem).clone());
                        }
                        _ => {}
                    }
                    self.want_elements(rhs, list);
                }
            }
            _ => {}
        }
    }

    /// The type of an operand of `::` that has the type `ty`, as an element of its list.
    pub(super) fn element(
        &mut self,
        op_node: &CstNode,
        tree: &OpTree<'_>,
        ty: Ty,
    ) -> Result<Ty, String> {
        let at = operand_place(tree);
        match self.wanted_at(at) {
            Some(want) => {
                self.supply_at(op_node, at, &want, &ty)?;
                Ok(want)
            }
            None => Ok(ty),
        }
    }

    /// Take the type that the application `node` of a function of type `fty` to `args`
    /// arguments is used as, before its arguments are read.
    pub(super) fn meet_wanted(&mut self, node: &CstNode, fty: &Ty, args: usize) {
        let Some(want) = self.wanted(node) else {
            return;
        };
        let mut result = self.known(fty);
        let mut left = args;
        while let Ty::Pi {
            implicit,
            name,
            cod,
            ..
        } = &result
        {
            if !implicit && left == 0 {
                break;
            }
            if name.is_some() {
                return;
            }
            left -= usize::from(!implicit);
            result = (**cod).clone();
        }
        let want = match inside(&want) {
            Some(t) if inside(&result).is_none() => t.clone(),
            _ => want,
        };
        if left > 0 || !has_lazy(&want) || matches!(result, Ty::Meta(_)) {
            return;
        }
        let mut s = self.s.clone();
        if unify(&mut s, &result, &want).is_ok() {
            self.s = s;
        }
    }

    /// Use the value of `node`, which has the type `actual`, where `expected` is needed.
    pub(super) fn supply(
        &mut self,
        node: &CstNode,
        expected: &Ty,
        actual: &Ty,
    ) -> Result<(), String> {
        self.supply_at(node, extent(core(node)), expected, actual)
    }

    /// [`Tc::supply`] of the value at `at`, where an error names `node`.
    pub(super) fn supply_at(
        &mut self,
        node: &CstNode,
        at: Place,
        expected: &Ty,
        actual: &Ty,
    ) -> Result<(), String> {
        let (e, a) = (self.known(expected), self.known(actual));
        let step = match (inside(&e), inside(&a)) {
            (None, None) | (Some(_), Some(_)) => return self.unify_at(node, expected, actual),
            (Some(t), None) => match a {
                Ty::Undetermined => Step::Unknown("Delay"),
                Ty::Meta(m) if !self.is_literal(m) => return self.postpone(node, at, e, a),
                _ => {
                    self.unify_at(node, t, &a)?;
                    Step::Delay
                }
            },
            (None, Some(t)) => match e {
                Ty::Undetermined => Step::Unknown("Force"),
                Ty::Meta(m) if !self.is_literal(m) => return self.postpone(node, at, e, a),
                _ => {
                    self.unify_at(node, &e, t)?;
                    Step::Force(t.clone())
                }
            },
        };
        self.lazy.steps.push((at, step));
        Ok(())
    }

    fn postpone(
        &mut self,
        node: &CstNode,
        at: Place,
        expected: Ty,
        actual: Ty,
    ) -> Result<(), String> {
        self.lazy.open.push(Open {
            node: node.clone(),
            at,
            expected,
            actual,
            gadt_refined: self.gadt_refined,
        });
        Ok(())
    }

    /// Whether the type `m` is that of a literal, which is never lazy.
    fn is_literal(&self, m: u32) -> bool {
        let is = |ty: &Ty| matches!(self.s.shallow(ty), Ty::Meta(x) if x == m);
        self.literals.iter().any(|l| is(&l.ty)) || self.is_str_meta(&Ty::Meta(m))
    }

    /// The type of the value at `at`, of the type `ty`, in a place that never takes a lazy value.
    pub(super) fn forced_at(&mut self, at: Place, ty: Ty) -> Ty {
        let known = self.known(&ty);
        let Some(t) = inside(&known) else {
            return ty;
        };
        self.lazy.steps.push((at, Step::Force(t.clone())));
        t.clone()
    }

    /// [`Tc::forced_at`] for the value of `node`.
    pub(super) fn forced(&mut self, node: &CstNode, ty: Ty) -> Ty {
        self.forced_at(extent(core(node)), ty)
    }

    pub(super) fn is_string(&self, ty: &Ty) -> bool {
        let ty = self.known(ty);
        *inside(&ty).unwrap_or(&ty) == string()
    }

    /// Decide the open places. The ones that their types still leave open get the step that
    /// Idris 2 takes: a lazy value is computed where any type fits, and a value of any type is
    /// delayed where a lazy one is needed. Returns whether a place was decided.
    pub(super) fn settle_lazy(&mut self) -> Result<bool, String> {
        let open = std::mem::take(&mut self.lazy.open);
        let before = open.len();
        for o in open {
            self.reopen(o, false)?;
        }
        if before == 0 || self.lazy.open.len() < before {
            return Ok(before > 0);
        }
        let first = self.lazy.open.remove(0);
        self.reopen(first, true)?;
        Ok(true)
    }

    fn reopen(&mut self, o: Open, last: bool) -> Result<(), String> {
        let gadt_refined = std::mem::replace(&mut self.gadt_refined, o.gadt_refined);
        let (e, a) = (self.known(&o.expected), self.known(&o.actual));
        let result = if last {
            let mut unknown = BTreeSet::new();
            for ty in &self.unknown {
                metas_of(&self.s.apply(ty), &mut unknown);
            }
            let is_unknown = |ty: &Ty| matches!(ty, Ty::Meta(m) if unknown.contains(m));
            if is_unknown(&e) {
                self.lazy.steps.push((o.at, Step::Unknown("Force")));
                Ok(())
            } else if is_unknown(&a) {
                self.lazy.steps.push((o.at, Step::Unknown("Delay")));
                Ok(())
            } else if let Some(t) = inside(&e) {
                self.lazy.steps.push((o.at, Step::Delay));
                self.unify_at(&o.node, t, &a)
            } else {
                let ty = inside(&a).unwrap_or(&a).clone();
                self.unify_at(&o.node, &e, &ty)?;
                self.lazy.steps.push((o.at, Step::Force(ty)));
                Ok(())
            }
        } else {
            self.supply_at(&o.node, o.at, &e, &a)
        };
        self.gadt_refined = gadt_refined;
        result
    }

    /// Give the lowering the steps.
    pub(super) fn record_steps(&mut self, decisions: &mut Decisions) {
        for (at, step) in std::mem::take(&mut self.lazy.steps) {
            let implied = match step {
                Step::Delay => Implied::Delay,
                Step::Force(ty) => Implied::Force(self.prim(&ty)),
                Step::Unknown(name) => Implied::Unknown(name),
            };
            decisions.implied.insert(at, implied);
        }
    }
}

impl LowerCtx {
    /// Whether the operator `op` is one of the prelude that computes with the values of both
    /// operands.
    pub(super) fn is_strict_op(&mut self, tc: &Tc, op_node: &CstNode, op: &str) -> bool {
        BUILTIN_OPS.contains(&op)
            && !matches!(op, "$" | "<|>" | "::")
            && !matches!(
                self.resolve(op_node, op, &BTreeMap::new()),
                Ok(Resolved::Ctor { .. } | Resolved::Fn { .. })
            )
            && tc
                .t
                .methods
                .get(op)
                .is_none_or(|ms| ms.iter().all(|(i, _)| tc.t.builtin_ifaces.contains(i)))
    }
}
