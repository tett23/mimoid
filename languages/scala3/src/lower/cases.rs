//! `case class` values with fields that change (ADR 0316): such a field holds a `Ref`, and the
//! fields of the body follow those of the constructor.

use super::{
    Binding, LowerCtx, TypedExpr, bind_all, is_float_type_text, named_value, patdef_bound_names,
    stat_has_keyword, template_stats, this_of, unsupported_expression,
};
use crate::classes::{ClassFieldMeta, ClassKind, ScalaClassMeta, linearized_ancestors};
use crate::typeck::parse_type_text;
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, clean_sym, ctor_hash, float_lit, int, make_con, prim, simple_fn, var,
};
use mimoid_lang_common::names::{derived_symbol, symbol_name};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// The type that the constructor of a `case class` tells apart, and what its fields hold.
#[derive(Clone)]
pub(super) struct Layout {
    pub symbol: String,
    pub tag: u32,
    /// The fields, and whether each one holds a `Ref`. The first ones are the parameters.
    pub fields: Vec<(ClassFieldMeta, bool)>,
    /// The number of the parameters.
    pub params: usize,
}

impl Layout {
    pub fn has_cells(&self) -> bool {
        self.fields.iter().any(|(_, cell)| *cell)
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|(f, _)| f.name == name)
    }

    /// The value of the field `i` that `binding` holds.
    pub fn read(&self, i: usize, binding: &str) -> FrontendExpr {
        if self.fields[i].1 {
            prim(PrimOp::RefGet, vec![var(binding)])
        } else {
            var(binding)
        }
    }
}

pub(super) fn layout(meta: &ScalaClassMeta) -> Option<Layout> {
    let body = meta.body_fields.iter().filter(|f| !f.is_lazy && f.has_init);
    (meta.kind == ClassKind::CaseClass).then(|| Layout {
        symbol: meta.symbol.clone(),
        tag: ctor_hash(&meta.symbol),
        fields: (meta.ctor_params.iter().map(|f| (f.clone(), f.is_var)))
            .chain(body.map(|f| (f.clone(), true)))
            .collect(),
        params: meta.ctor_params.len(),
    })
}

/// The function that makes a value from the parameters.
fn maker(symbol: &str) -> String {
    derived_symbol(symbol, "make")
}

impl LowerCtx {
    /// The layout of the `case class` `symbol` if some of its fields hold a `Ref`.
    pub(super) fn cell_layout(&self, symbol: &str) -> Option<Layout> {
        let layout = layout(self.class_metas.get(symbol)?)?;
        layout.has_cells().then_some(layout)
    }

    /// The number of the fields of the constructor `symbol`, whose parameters are `arity`.
    pub(super) fn con_arity(&self, symbol: &str, arity: usize) -> usize {
        self.cell_layout(symbol).map_or(arity, |l| l.fields.len())
    }

    /// The value that the constructor `symbol` makes of `args`.
    pub(super) fn construct(
        &self,
        symbol: &str,
        tag: u32,
        args: Vec<FrontendExpr>,
    ) -> FrontendExpr {
        if self.cell_layout(symbol).is_some() {
            app(maker(symbol), args)
        } else {
            make_con(tag, symbol, args)
        }
    }

    /// The alternative for a value with this layout. `body` gets the variables of its fields.
    pub(super) fn layout_alt(
        &mut self,
        layout: &Layout,
        body: impl FnOnce(&mut Self, &[String]) -> FrontendExpr,
    ) -> FrontendAlt {
        self.ctors
            .register_fixed(&layout.symbol, layout.tag, layout.fields.len());
        let bindings: Vec<String> = layout
            .fields
            .iter()
            .map(|_| self.fresh.fresh("_cf"))
            .collect();
        let body = body(self, &bindings);
        FrontendAlt {
            tag: layout.tag,
            ctor_name: layout.symbol.clone(),
            bindings,
            body,
        }
    }

    /// What a name in a `case class` stands for: the field `f` in the variable `v`.
    pub(super) fn field_binding(&mut self, f: &ClassFieldMeta, cell: bool, v: &str) -> Binding {
        let (is_float, is_array) = (f.is_float, f.is_array);
        if !cell {
            let var = v.to_owned();
            return Binding::Val {
                var,
                is_float,
                is_array,
            };
        }
        if let Some(ty) = self.library_ty(parse_type_text(&f.ty, &BTreeSet::new())) {
            self.var_tys.insert(v.to_owned(), ty);
        }
        Binding::MutCell {
            cell: v.to_owned(),
            is_float,
            is_array,
        }
    }

    /// A statement in the body of a `case class` or an `enum` runs for each new value, which
    /// nothing here does.
    pub(super) fn reject_body_statements(&mut self, decl: &CstNode) -> Result<(), String> {
        for stat in template_stats(decl) {
            if stat.child_rule("Def").is_none()
                && let Some(e) = stat.child_rule("Expr")
            {
                self.reject_expr(e)?;
            }
        }
        Ok(())
    }

    /// The function that makes a value whose fields change. The fields of the body are set in the
    /// written order after the value exists, as in Scala, so that they can use its methods.
    pub(super) fn lower_maker(
        &mut self,
        meta: &ScalaClassMeta,
        cd: &CstNode,
    ) -> Result<(), String> {
        let Some(layout) = self.cell_layout(&meta.symbol) else {
            return self.reject_body_statements(cd);
        };
        let this = self.fresh.fresh("_this");
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::from([this.clone()]);
        self.var_classes.insert(this.clone(), meta.symbol.clone());
        for name in ["this".to_owned(), this_of(&symbol_name(&meta.symbol))] {
            let var = this.clone();
            let this = Binding::Val {
                var,
                is_float: false,
                is_array: false,
            };
            env.insert(name, this);
        }
        let mut params = Vec::new();
        let mut lets = Vec::new();
        let mut values = Vec::new();
        for (i, (f, cell)) in layout.fields.iter().enumerate() {
            let v = self.fresh.fresh(&format!("_{}", clean_sym(&f.name)));
            let start = if i < layout.params {
                let param = self.fresh.fresh("_param");
                params.push(param.clone());
                var(param)
            } else {
                // default: the value of a field before its initializer runs
                match f.ty.trim() {
                    "Boolean" => bool_lit(false), // default: as above
                    _ if f.is_float => float_lit(0.0),
                    _ => int(0), // default: as above
                }
            };
            let held = if *cell {
                prim(PrimOp::RefNew, vec![start])
            } else {
                start
            };
            lets.push((v.clone(), held));
            scope.insert(v.clone());
            env.insert(f.name.clone(), self.field_binding(f, *cell, &v));
            values.push(var(v));
        }
        self.ctors
            .register_fixed(&layout.symbol, layout.tag, layout.fields.len());
        lets.push((this.clone(), make_con(layout.tag, &layout.symbol, values)));

        let outer_class = self.current_class.replace(meta.symbol.clone());
        let outer_this = self.current_this.replace(this.clone());
        for stat in template_stats(cd) {
            let Some(def) = stat.child_rule("Def") else {
                if let Some(e) = stat.child_rule("Expr") {
                    self.reject_expr(e)?;
                }
                continue;
            };
            let Some(pd) = def.child_rule("PatDef") else {
                continue;
            };
            if stat_has_keyword(stat, "lazy") || pd.child_rule("Body").is_none() {
                continue;
            }
            if pd.child_rule("Ids").is_none() {
                self.reject_expr(pd)?;
                continue;
            }
            let names = patdef_bound_names(pd);
            let is_real = pd
                .child_rule("Type")
                .is_some_and(|t| is_float_type_text(&t.collect_text()));
            // `var a, b = e` runs `e` for each name.
            for name in names {
                let Some(Binding::MutCell { cell, .. }) = env.get(&name).cloned() else {
                    continue;
                };
                let value = self.lower_initializer(pd, &env, &scope)?;
                let widen = is_real && !value.is_float;
                let value = super::promote_if_needed(value.expr, false, widen);
                let set = prim(PrimOp::RefSet, vec![var(cell), value]);
                lets.push((self.fresh.fresh("_init"), set));
            }
        }
        self.current_class = outer_class;
        self.current_this = outer_this;
        let body = bind_all(lets, var(this));
        self.funcs
            .push(simple_fn(maker(&meta.symbol), true, params, body));
        Ok(())
    }

    /// The `case class` whose own `copy` a call `recv.copy(…)` runs.
    fn copied_class(&self, recv: &TypedExpr) -> Option<Layout> {
        let class = recv.class_sym.as_deref()?;
        let own_copy = linearized_ancestors(class, &self.class_metas)
            .iter()
            .filter_map(|a| self.class_metas.get(a))
            .any(|m| m.methods.iter().any(|d| d.name == "copy"));
        if own_copy {
            return None;
        }
        layout(self.class_metas.get(class)?)
    }

    /// `recv.copy(…)` with the arguments `list`. The fields without an argument keep their values.
    pub(super) fn lower_copy(
        &mut self,
        recv: &TypedExpr,
        list: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        let Some(layout) = self.copied_class(recv) else {
            return Ok(None);
        };
        let items = match list.child_rule("ParArgumentExprs") {
            Some(list) => list
                .child_rule("ExprsInParens")
                .map_or_else(Vec::new, |e| e.child_rules("ExprInParens")),
            None => return Err(unsupported_expression(list)),
        };
        let from = self.fresh.fresh("_recv");
        let mut lets = vec![(from.clone(), recv.expr.clone())];
        let mut given: Vec<Option<String>> = vec![None; layout.params];
        for (i, item) in items.into_iter().enumerate() {
            let (field, value) = match named_value(item) {
                Some((name, body)) => {
                    let field = layout.index(&name).filter(|i| *i < layout.params);
                    (field, self.lower_body(body, env, scope)?)
                }
                None => match super::value_in_parens(item) {
                    Ok(e) => (Some(i), self.lower_maybe_placeholder(e, None, env, scope)?),
                    Err(e) => return Err(unsupported_expression(e)),
                },
            };
            let Some(slot) = field.and_then(|i| given.get_mut(i)) else {
                return Err(unsupported_expression(item));
            };
            if slot.is_some() {
                return Err(unsupported_expression(item));
            }
            let v = self.fresh.fresh("_arg");
            *slot = Some(v.clone());
            let field = &layout.fields[field.unwrap_or(i)].0;
            let widen = field.is_float && !value.is_float;
            let ty = parse_type_text(&field.ty, &BTreeSet::new());
            let value = self.maybe_wrap_sam(value, &ty);
            lets.push((v, super::promote_if_needed(value.expr, false, widen)));
        }
        let alt = self.layout_alt(&layout, |ctx, fields| {
            let args = given
                .iter()
                .enumerate()
                .map(|(i, v)| match v {
                    Some(v) => var(v),
                    None => layout.read(i, &fields[i]),
                })
                .collect();
            ctx.construct(&layout.symbol, layout.tag, args)
        });
        let expr = bind_all(lets, case_expr(var(from), vec![alt], None));
        Ok(Some(TypedExpr {
            expr,
            ..recv.clone()
        }))
    }

    /// The `case class`es with a `var` named `name` that a value of the class `class` can be.
    pub(super) fn assignable_cases(&self, class: Option<&str>, name: &str) -> Vec<Layout> {
        self.class_metas
            .values()
            .filter(|m| {
                class.is_none_or(|c| {
                    linearized_ancestors(&m.symbol, &self.class_metas)
                        .iter()
                        .any(|a| a == c)
                })
            })
            .filter_map(layout)
            .filter(|l| l.index(name).is_some_and(|i| l.fields[i].0.is_var))
            .collect()
    }

    /// The alternatives that write `value` to the field `name` of the `cases`.
    pub(super) fn set_alts(
        &mut self,
        cases: &[Layout],
        name: &str,
        value: &str,
    ) -> Vec<FrontendAlt> {
        cases
            .iter()
            .filter_map(|l| Some((l, l.index(name)?)))
            .map(|(l, i)| {
                self.layout_alt(l, |_, fields| {
                    prim(PrimOp::RefSet, vec![var(&fields[i]), var(value)])
                })
            })
            .collect()
    }

    /// The alternatives that read the field `name` of the `case class` `class` of another file.
    pub(super) fn read_alt(&mut self, class: &str, name: &str) -> Option<FrontendAlt> {
        let layout = layout(self.class_metas.get(class)?)?;
        let i = layout.index(name)?;
        Some(self.layout_alt(&layout, |_, fields| layout.read(i, &fields[i])))
    }
}
