//! The lazy values of F# (ADR 0298): `lazy e`, `Lazy<T>.Create`, the members of a lazy value and
//! the pattern `Lazy p`. A lazy value remembers its value, or the exception of its computation.

use super::{Binding, LowerCtx, TypedExpr, atomic_base_ident, dot_target_name};
use crate::typeck::{LAZY, argument_of, is_lazy_create, is_unchecked_defaultof};
use mimoid::frontend_ir::{CycleMode, FrontendCoreModule, FrontendExpr, OriginId, RuntimeOrigin};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::infer::place_of;
use mimoid_lang_common::ir::{call_closure, let_in, unit, var};
use mimoid_lang_common::lazy_value;
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// The thunk of a lazy value, whose module has [`CYCLE_MESSAGE`] as its only origin.
const CYCLE: CycleMode = CycleMode::BlackholeAt(OriginId(0));
const CYCLE_MESSAGE: &str =
    "fsharp: a lazy value needs its own value (System.InvalidOperationException)\n";

/// Give `module`, which has the constructors of lazy values, the text of [`CYCLE`].
pub(super) fn add_origin(module: &mut FrontendCoreModule) {
    if module.ctors.iter().any(|c| c.name == lazy_value::LAZY) {
        module.origins = vec![RuntimeOrigin {
            cyclic_message: CYCLE_MESSAGE.to_owned(),
        }];
    }
}

impl LowerCtx {
    /// `lazy e`
    pub(super) fn lazy_value(&mut self, e: FrontendExpr) -> TypedExpr {
        lazy_value::register(&mut self.ctors.borrow_mut());
        TypedExpr::scalar(lazy_value::delay_keeping_errors(&mut self.fresh, CYCLE, e))
    }

    /// The function that the compiler knows at the start of `atomic`, and the number of postfixes
    /// that its name takes.
    pub(super) fn known_function(
        &mut self,
        atomic: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Option<(TypedExpr, usize)>, String> {
        if let Some(default) = self.unchecked_defaultof(atomic, env) {
            return Ok(Some(default));
        }
        match self.lazy_create(atomic, env) {
            None => match self.object_function_at(atomic, env)? {
                None => self.library_function(atomic, env),
                f => Ok(f),
            },
            create => Ok(create),
        }
    }

    /// `Unchecked.defaultof<'T>` at the start of `atomic`, and the number of postfixes that its
    /// name takes.
    fn unchecked_defaultof(
        &mut self,
        atomic: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Option<(TypedExpr, usize)> {
        let base = atomic_base_ident(atomic.child_rule("AtomCore")?)?;
        if env.contains_key(&base) {
            return None;
        }
        let mut path = vec![base];
        for (i, pf) in atomic.child_rules("PostFix").into_iter().enumerate() {
            if let Some(target) = pf.child_rule("DotTarget") {
                path.push(dot_target_name(target));
            } else if pf.child_rule("TypeArgsAdj").is_none() {
                return None;
            }
            if is_unchecked_defaultof(&path) {
                if self.resolve_name(&path).is_some() {
                    return None;
                }
                let place = (place_of(atomic).0, place_of(pf).1);
                let table = self.env.inference.tables.get(self.input_index);
                let ty = table.and_then(|t| t.get(place)).cloned();
                return Some((self.default_value(ty.as_ref()), i + 1));
            }
        }
        None
    }

    /// Whether `atomic` is the member `Force` of a lazy value.
    pub(super) fn is_force(&self, atomic: &CstNode) -> bool {
        let postfixes = atomic.child_rules("PostFix");
        let Some((last, before)) = postfixes.split_last() else {
            return false;
        };
        let Some(receiver) = before.last().copied().or(atomic.child_rule("AtomCore")) else {
            return false;
        };
        let place = (place_of(atomic).0, place_of(receiver).1);
        let table = self.env.inference.tables.get(self.input_index);
        last.child_rule("DotTarget")
            .is_some_and(|t| dot_target_name(t) == "Force")
            && table
                .and_then(|t| t.get(place))
                .is_some_and(|ty| argument_of(ty, LAZY).is_some())
    }

    /// The function `Lazy<T>.Create` at the start of `atomic`, and the number of postfixes that
    /// its name takes.
    fn lazy_create(
        &mut self,
        atomic: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Option<(TypedExpr, usize)> {
        let base = atomic_base_ident(atomic.child_rule("AtomCore")?)?;
        if env.contains_key(&base) {
            return None;
        }
        let mut path = vec![base];
        for (i, pf) in atomic.child_rules("PostFix").into_iter().enumerate() {
            if let Some(target) = pf.child_rule("DotTarget") {
                path.push(dot_target_name(target));
            } else if pf.child_rule("TypeArgsAdj").is_none() {
                return None;
            }
            if is_lazy_create(&path) {
                if self.resolve_name(&path).is_some() || self.lookup_type_info(LAZY).is_some() {
                    return None;
                }
                let f = self.fresh.fresh("_lf");
                let value = self.lazy_value(call_closure(var(&f), vec![unit()]));
                let create = self.lift_closure(vec![f], value.expr, &BTreeSet::new());
                return Some((TypedExpr::scalar(create), i + 1));
            }
        }
        None
    }

    /// The member `name` of `receiver`, when it is a lazy value and has the member.
    pub(super) fn lazy_member(
        &mut self,
        receiver: &TypedExpr,
        name: &str,
        scope: &BTreeSet<String>,
    ) -> Option<TypedExpr> {
        argument_of(receiver.ty.as_ref()?, LAZY)?;
        if !matches!(name, "Value" | "Force" | "IsValueCreated") {
            return None;
        }
        lazy_value::register(&mut self.ctors.borrow_mut());
        let x = receiver.expr.clone();
        Some(TypedExpr::scalar(match name {
            "Value" => lazy_value::force_keeping_errors(&mut self.fresh, x),
            "IsValueCreated" => lazy_value::is_known(&mut self.fresh, x),
            _ => {
                let (l, u) = (self.fresh.fresh("_ll"), self.fresh.fresh("_lu"));
                let value = lazy_value::force_keeping_errors(&mut self.fresh, var(&l));
                let mut scope = scope.clone();
                scope.insert(l.clone());
                let force = self.lift_closure(vec![u], value, &scope);
                let_in(l, x, force)
            }
        }))
    }

    /// The pattern `Lazy p`, unless the program defines a constructor with this name.
    pub(super) fn lazy_pattern(&self, path: &[String], args: &[Pat]) -> Option<Pat> {
        let ([name], [inner]) = (path, args) else {
            return None;
        };
        if name != LAZY || self.resolve_pattern_ctor(path).is_some() {
            return None;
        }
        lazy_value::register(&mut self.ctors.borrow_mut());
        Some(Pat::Lazy(Box::new(inner.clone())))
    }
}
