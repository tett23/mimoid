//! The values that `{ X = 1 }`, `{ r with X = 1 }` and `new T(...)` make.

use super::{
    Binding, LowerCtx, RecordDef, TypedExpr, error_at, plain_name, unresolved_at,
    unsupported_expression, written_key,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{case_expr, let_in, make_con, prim, unit, var};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// A field of a record expression.
struct Field {
    /// `M`, `T` or `M.T` of a field that is written `M.T.Name`
    qualifier: Vec<String>,
    name: String,
    value: FrontendExpr,
}

impl LowerCtx {
    fn lower_fields(
        &mut self,
        fields: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<Field>, String> {
        let mut result = Vec::new();
        for field in fields.child_rules("RecordExprField") {
            let (Some(path), Some(value)) =
                (field.child_rule("LongIdent"), field.child_rule("ValueAt"))
            else {
                return Err(unsupported_expression(field));
            };
            let mut path = path.collect_text();
            path.retain(|c| !c.is_whitespace());
            let mut qualifier: Vec<String> = path.split('.').map(ToOwned::to_owned).collect();
            let name = qualifier.pop().unwrap_or_default();
            let items = value.child_rules("SeqItem");
            let value = self.lower_seq_items(&items, env, scope)?.expr;
            result.push(Field {
                qualifier,
                name,
                value,
            });
        }
        Ok(result)
    }

    /// `{ X = 1 }` or `{ r with X = 1 }` at `node`, whose braces have `body`.
    pub(super) fn lower_record(
        &mut self,
        node: &CstNode,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let fields = body
            .child_rule("RecordExprFieldsAt")
            .filter(|_| !body.has_token("inherit"))
            .ok_or_else(|| unsupported_expression(node))?;
        if let Some(copied) = body.child_rule("AppExpr") {
            let copied = self.lower_app_expr(copied, env, scope)?;
            return self.copy_record(node, copied, fields, env, scope);
        }
        let fields = self.lower_fields(fields, env, scope)?;
        let mut qualifiers = fields.iter().map(|f| &f.qualifier);
        let qualifier = qualifiers.rfind(|q| !q.is_empty()).cloned();
        let qualifier = qualifier.unwrap_or_default();
        let names: BTreeSet<&String> = fields.iter().map(|f| &f.name).collect();
        // The type that the inference found comes first (ADR 0324).
        let inferred = self
            .type_at(node)
            .and_then(|t| self.record_type(&t, &names));
        let own = self.records.iter().rev().find(|r| {
            r.start < self.here
                && r.fields.len() == names.len()
                && r.fields.iter().all(|f| names.contains(f))
                && qualifier.last().is_none_or(|q| q == plain_name(&r.name))
        });
        let record = inferred
            .or_else(|| own.cloned())
            .or_else(|| self.foreign_record(&qualifier, &names).map(|(_, r)| r))
            .filter(|_| names.len() == fields.len())
            .ok_or_else(|| {
                let is_unknown = |f: &&Field| self.records_with_field(&f.name).is_empty();
                match fields.iter().find(is_unknown) {
                    Some(f) => unresolved_at(node, &f.name),
                    None => unsupported_expression(node),
                }
            })?;
        Ok(self.make_record(record, fields))
    }

    /// The record type `ty`, when it has exactly the fields `names`.
    fn record_type(&self, ty: &Ty, names: &BTreeSet<&String>) -> Option<RecordDef> {
        let (module, name) = ty.head_con()?.rsplit_once('.')?;
        let module = ModulePath::from_dotted(module);
        let ctor = qualified_symbol(&module, name);
        let own = self.records.iter().find(|r| r.ctor == ctor);
        let is_this = |key: &str| key == name;
        let record = own
            .cloned()
            .or_else(|| Some(self.record_of(&module, true, Some(&is_this), names)?.1))
            .filter(|r| r.fields.len() == names.len())
            .filter(|r| r.fields.iter().all(|f| names.contains(f)))?;
        let (ctor, size) = (record.ctor.clone(), record.fields.len());
        let mut ctors = self.ctors.borrow_mut();
        ctors.register_fixed(ctor, record.tag, size);
        Some(record)
    }

    /// The values are computed in the order in which the fields are written.
    fn make_record(&mut self, record: RecordDef, fields: Vec<Field>) -> TypedExpr {
        let is_ordered = fields.iter().map(|f| &f.name).eq(&record.fields);
        let (values, bound): (Vec<_>, Vec<_>) = if is_ordered {
            (fields.into_iter().map(|f| f.value).collect(), Vec::new())
        } else {
            let bound = self.bind_fields(fields);
            let value = |name: &String| {
                bound
                    .iter()
                    .find(|(f, ..)| f == name)
                    .map(|(_, v, _)| var(v))
            };
            // Each field of the record is in `fields`.
            let values = record.fields.iter().filter_map(value).collect();
            (values, bound)
        };
        let values = values
            .into_iter()
            .enumerate()
            .map(|(i, value)| self.stored(&record.ctor, i, value))
            .collect();
        let made = make_con(record.tag, record.ctor, values);
        TypedExpr::scalar(let_fields(bound, made)).with_type_name(Some(record.name))
    }

    /// The name, a new variable and the value of each field.
    fn bind_fields(&mut self, fields: Vec<Field>) -> Vec<(String, String, FrontendExpr)> {
        fields
            .into_iter()
            .map(|f| (f.name, self.fresh.fresh("_field"), f.value))
            .collect()
    }

    /// `{ copied with fields }`. The record types with the fields have different tags, so the
    /// value of `copied` tells which one it is, as in `r.X`.
    fn copy_record(
        &mut self,
        node: &CstNode,
        copied: TypedExpr,
        fields: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let fields = self.lower_fields(fields, env, scope)?;
        // `{ r with A.B = 1 }` changes the field `B` of the field `A` when `A` is not a type or
        // a module. A name that is both is not decided here.
        let names_field = |f: &Field| {
            let q = &f.qualifier;
            q.first().is_some_and(|first| {
                !self.records_with_field(first).is_empty()
                    || (self.lookup_type_info(&q.join(".")).is_none()
                        && self.resolve_module_ref(q, false).is_none())
            })
        };
        if fields.iter().any(names_field) {
            return Err(unsupported_expression(node));
        }
        let bound = self.bind_fields(fields);
        let of_field: Vec<_> = bound
            .iter()
            .map(|(name, ..)| self.records_with_field(name))
            .collect();
        let Some((first, others)) = of_field.split_first() else {
            return Err(unsupported_expression(node));
        };
        let mut alts = Vec::new();
        for (ctor, tag, arity, index) in first {
            let place_in = |records: &Vec<(String, u32, usize, usize)>| {
                let mut records = records.iter();
                records.find(|r| r.0 == *ctor).map(|r| r.3)
            };
            let Some(places) = others.iter().map(place_in).collect::<Option<Vec<_>>>() else {
                continue;
            };
            let bindings: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_rf")).collect();
            let mut values: Vec<FrontendExpr> = bindings.iter().map(var).collect();
            let mut is_new = vec![false; *arity];
            let places = std::iter::once(*index).chain(places);
            for (place, (_, new, _)) in places.zip(&bound) {
                values[place] = var(new);
                is_new[place] = true;
            }
            // The copy does not share the cells.
            let values = values.into_iter().enumerate().map(|(i, value)| {
                let value = if !is_new[i] && self.holds_cell(ctor, i) {
                    prim(PrimOp::RefGet, vec![value])
                } else {
                    value
                };
                self.stored(ctor, i, value)
            });
            let values = values.collect();
            alts.push(FrontendAlt {
                tag: *tag,
                ctor_name: ctor.clone(),
                bindings,
                body: make_con(*tag, ctor.clone(), values),
            });
        }
        if alts.is_empty() {
            return Err(error_at(node, "no record type has all these fields"));
        }
        let record = self.fresh.fresh("_copied");
        let result = let_fields(bound, case_expr(var(&record), alts, None));
        let result = let_in(record, copied.expr, result);
        Ok(TypedExpr::scalar(result).with_type_name(copied.type_name))
    }

    /// `new T(argument)` is `T(argument)` for a class `T` of the inputs.
    pub(super) fn lower_new(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let path = class_path(node).ok_or_else(|| unsupported_expression(node))?;
        if let Some(name) = self.exception_named(&path) {
            let args = match node.child_rule("Atomic") {
                Some(arg) if !arg.child_rules("PostFix").is_empty() => {
                    return Err(unsupported_expression(node));
                }
                Some(arg) if arg.collect_text().trim() != "()" => {
                    vec![self.lower_atomic(arg, env, scope)?]
                }
                _ => Vec::new(),
            };
            return self.new_exception(node, name, args);
        }
        let constructor = self
            .resolve_name(&path)
            .filter(|r| self.is_class_constructor(r.symbol()))
            .ok_or_else(|| self.unresolved(node, &path))?;
        let args = match node.child_rule("Atomic") {
            Some(arg) if !arg.child_rules("PostFix").is_empty() => {
                return Err(unsupported_expression(node));
            }
            Some(arg) if arg.collect_text().trim() != "()" => {
                vec![self.lower_atomic(arg, env, scope)?]
            }
            _ => vec![TypedExpr::scalar(unit())],
        };
        Ok(self.apply_resolved(constructor, args))
    }

    /// Whether the function `symbol` is the constructor of a class.
    pub(super) fn is_class_constructor(&self, symbol: &str) -> bool {
        let made = self.lookup_ret_type(symbol);
        made.and_then(|name| self.lookup_type_info(&name))
            .is_some_and(|info| info.ctor_sym.as_deref() == Some(symbol))
    }
}

fn let_fields(bound: Vec<(String, String, FrontendExpr)>, body: FrontendExpr) -> FrontendExpr {
    bound
        .into_iter()
        .rfold(body, |body, (_, name, value)| let_in(name, value, body))
}

/// The path of the class `T` in `new T<...>(...)`, or `None` when `T` is not a name.
pub(crate) fn class_path(new: &CstNode) -> Option<Vec<String>> {
    let text = new.child_rule("AppType")?.collect_text();
    let path: Vec<String> = written_key(&text).split('.').map(str::to_owned).collect();
    let is_name = |p: &String| {
        !p.is_empty()
            && plain_name(p)
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '\''))
    };
    path.iter().all(is_name).then_some(path)
}
