//! The values of the interfaces of the inputs (ADR 0366).
//!
//! A value of an interface is a table of its members. So an instance of a class, or a value of an
//! interface that inherits another one, becomes another value where that interface is needed.

use super::{LowerCtx, TypeMemberInfo, TypedExpr, error_at, unsupported_expression, written_key};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr};
use mimoid_lang_common::ir::{app, case_expr, let_in, make_con, var};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

impl LowerCtx {
    /// Whether `info` is the interface with the symbol `target`, inherits it or implements it.
    fn interface_inherits(&self, info: &TypeMemberInfo, target: &str) -> bool {
        let mut work = vec![info.clone()];
        let mut seen = BTreeSet::new();
        while let Some(current) = work.pop() {
            if current.vtable_sym.as_deref() == Some(target) {
                return true;
            }
            if !seen.insert(current.vtable_sym.or(current.ctor_sym)) {
                continue;
            }
            work.extend(
                current
                    .interface_parents
                    .iter()
                    .filter_map(|name| self.lookup_type_info(&written_key(name))),
            );
        }
        false
    }

    /// `value :> target`, or `None` when `target` is not another interface of the inputs.
    pub(super) fn interface_cast(
        &mut self,
        value: TypedExpr,
        target: &CstNode,
    ) -> Result<Option<TypedExpr>, String> {
        let target_name = written_key(&target.collect_text());
        let source = value.type_name.as_deref();
        let source = source.and_then(|name| self.lookup_type_info(name));
        let wanted = self.lookup_type_info(&target_name);
        let (Some(source), Some(wanted)) = (source, wanted.filter(|i| i.is_interface)) else {
            return Ok(None);
        };
        if source.vtable_sym == wanted.vtable_sym {
            return Ok(None);
        }
        let table = self
            .interface_value(value.expr, &source, wanted)
            .map_err(|why| error_at(target, &why))?
            .ok_or_else(|| unsupported_expression(target))?;
        let table = TypedExpr::scalar(table).with_type_name(Some(target_name));
        Ok(Some(table))
    }

    /// The value `e` of the type `from` where the context needs the type `to`, or `None` when `to`
    /// is not another interface that `from` inherits or implements.
    pub(super) fn as_interface(&mut self, from: &Ty, to: &Ty, e: &TypedExpr) -> Option<TypedExpr> {
        let name = to.head_con()?;
        if e.type_name.as_deref() == Some(name) {
            return None;
        }
        let wanted = self.lookup_type_info(name).filter(|i| i.is_interface)?;
        let source = self.lookup_type_info(from.head_con()?)?;
        let table = self.interface_value(e.expr.clone(), &source, wanted);
        Some(TypedExpr::scalar(table.ok()??).of_type(to))
    }

    /// The value `value` of the type `source` as a value of the interface `target`. It is `None`
    /// for a part of `source` that has no lowering, which its definition reports.
    fn interface_value(
        &mut self,
        value: FrontendExpr,
        source: &TypeMemberInfo,
        target: TypeMemberInfo,
    ) -> Result<Option<FrontendExpr>, String> {
        let target = self.interface_layout(target)?;
        let (Some(symbol), Some(tag)) = (target.vtable_sym, target.vtable_tag) else {
            return Ok(None);
        };
        // A class also has the interfaces of its bases.
        let mut classes = std::iter::successors(Some(source.clone()), |i| self.base_of(i));
        let source = classes
            .find(|i| self.interface_inherits(i, &symbol))
            .ok_or("unsupported interface cast")?;
        let slots = target.vtable_slots;
        self.ctors
            .borrow_mut()
            .register_fixed(&symbol, tag, slots.len());
        if source.is_interface {
            let source = self.interface_layout(source)?;
            let (Some(from), Some(from_tag)) = (source.vtable_sym, source.vtable_tag) else {
                return Ok(None);
            };
            self.ctors
                .borrow_mut()
                .register_fixed(&from, from_tag, source.vtable_slots.len());
            let fields: BTreeMap<&str, String> = source
                .vtable_slots
                .iter()
                .map(|name| (name.as_str(), self.fresh.fresh("_slot")))
                .collect();
            let picked: Option<Vec<_>> = slots
                .iter()
                .map(|slot| fields.get(slot.as_str()).map(var))
                .collect();
            let bindings = source.vtable_slots.iter();
            let bindings = bindings.map(|name| fields[name.as_str()].clone()).collect();
            return Ok(picked.map(|picked| {
                let alt = FrontendAlt {
                    tag: from_tag,
                    ctor_name: from,
                    bindings,
                    body: make_con(tag, symbol, picked),
                };
                case_expr(value, vec![alt], None)
            }));
        }
        let inherits = |name: &&String| {
            let info = self.lookup_type_info(&written_key(name));
            info.is_some_and(|i| self.interface_inherits(&i, &symbol))
        };
        let Some(owner) = source.interface_parents.iter().find(inherits) else {
            return Ok(None);
        };
        let receiver = self.fresh.fresh("_interface_receiver");
        let captures = BTreeSet::from([receiver.clone()]);
        let mut methods = Vec::new();
        for name in &slots {
            let (method, arity, getter, _) = source
                .methods
                .get(&format!("{owner}.{name}"))
                .ok_or_else(|| format!("missing interface member `{name}`"))?;
            let params: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_arg")).collect();
            let args = std::iter::once(&receiver).chain(&params).map(var).collect();
            let params = if *getter {
                vec![self.fresh.fresh("_unit")]
            } else {
                params
            };
            methods.push(self.lift_closure(params, app(method, args), &captures));
        }
        let table = make_con(tag, symbol, methods);
        Ok(Some(let_in(receiver, value, table)))
    }
}
