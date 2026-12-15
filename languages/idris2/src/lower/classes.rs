//! Lowering of `record`s, `interface`s and implementations, and of the expressions whose
//! meaning the type checker decided (ADR 0057).

use super::check::Decision;
use super::tables::{
    IfaceInfo, Tables, iface_items, impl_defs, impl_header, impl_symbol, record_ctor_name,
    record_fields,
};
use super::{Binding, LowerCtx, TypedExpr, clause_head_and_arity, clean_idr_name};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr};
use mimoid_lang_common::ir::{
    app, call_closure, case_expr, clean_sym, closure, let_in, make_con, simple_fn, var,
};
use mimoid_lang_common::names::ModulePath;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Dict, DictLayout, Ty, dict_field, lower_dict};
use std::collections::{BTreeMap, BTreeSet};

fn layout(t: &Tables, iface: &str) -> Option<DictLayout> {
    t.ifaces.get(iface).map(|i| DictLayout {
        tag: i.tag,
        ctor: i.ctor_sym.clone(),
        arity: i.arity(),
    })
}

/// The number of explicit arguments of a type.
fn explicit_arity(t: &Ty) -> usize {
    match t {
        Ty::Pi {
            implicit: true,
            cod,
            ..
        } => explicit_arity(cod),
        Ty::Pi { cod, .. } => 1 + explicit_arity(cod),
        _ => 0,
    }
}

fn result_ty(t: &Ty) -> &Ty {
    match t {
        Ty::Pi { cod, .. } => result_ty(cod),
        other => other,
    }
}

/// A lowered value whose type is `t`.
fn typed(expr: FrontendExpr, t: &Ty) -> TypedExpr {
    match t {
        Ty::Con(c) if c == "String" => TypedExpr::text(expr),
        Ty::Con(c) if c == "Double" => TypedExpr::float(expr),
        _ => TypedExpr::scalar(expr),
    }
}

/// The field a projection node names: `f`, `R.f`, `(.f)` or `.f`.
fn field_name(n: &CstNode) -> String {
    let raw = n.collect_text();
    let raw = raw
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    raw.rsplit('.').next().unwrap_or(raw).to_owned()
}

impl LowerCtx {
    pub(super) fn decision(&self, n: &CstNode) -> Option<Decision> {
        self.decisions.get(&n.span.start.offset).cloned()
    }

    pub(super) fn lower_dict_expr(&mut self, d: &Dict) -> FrontendExpr {
        let t = self.tables.clone();
        lower_dict(d, &self.dict_params, &|i| layout(&t, i), &mut self.fresh)
    }

    /// The value of method `index` of `iface` from `dict`.
    fn method_value(
        &mut self,
        iface: &str,
        index: usize,
        dict: &Dict,
    ) -> Option<(FrontendExpr, Ty)> {
        let t = self.tables.clone();
        let info = t.ifaces.get(iface)?;
        let l = layout(&t, iface)?;
        let d = self.lower_dict_expr(dict);
        let v = dict_field(d, &l, info.iface.supers.len() + index, &mut self.fresh);
        Some((v, info.iface.methods.get(index)?.1.clone()))
    }

    /// A name the checker decided (a projection or a method), applied to `args`.
    pub(super) fn lower_decided_name(
        &mut self,
        nm: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Option<Result<TypedExpr, String>> {
        match self.decision(nm)? {
            Decision::Field { record } => Some(self.lower_projection(nm, &record, args)),
            Decision::Method { iface, index, dict } => {
                let (v, mty) = self.method_value(&iface, index, &dict)?;
                let res = result_ty(&mty).clone();
                Some(Ok(if args.is_empty() {
                    typed(v, &mty)
                } else {
                    typed(
                        call_closure(v, args.into_iter().map(|a| a.expr).collect()),
                        &res,
                    )
                }))
            }
            _ => None,
        }
    }

    fn lower_projection(
        &mut self,
        nm: &CstNode,
        record: &str,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let t = self.tables.clone();
        let f = field_name(nm);
        let r = t.records.get(record).ok_or_else(|| {
            format!(
                "{}:{}: unknown record `{record}`",
                nm.span.start.line, nm.span.start.column
            )
        })?;
        let i = r.field_index(&f).ok_or_else(|| {
            format!(
                "{}:{}: `{f}` is not a field of `{record}`",
                nm.span.start.line, nm.span.start.column
            )
        })?;
        let sym = r.proj_syms[i].clone();
        let fty = r.fields[i].1.clone();
        let mut it = args.into_iter();
        let Some(first) = it.next() else {
            return Ok(TypedExpr::scalar(self.eta_closure(&sym, Vec::new(), 1)));
        };
        let v = app(sym, vec![first.expr]);
        let rest: Vec<FrontendExpr> = it.map(|a| a.expr).collect();
        Ok(if rest.is_empty() {
            typed(v, &fty)
        } else {
            TypedExpr::scalar(call_closure(v, rest))
        })
    }

    /// `e.f` after `e` is lowered.
    pub(super) fn lower_postfix_proj(
        &mut self,
        pp: &CstNode,
        base: TypedExpr,
    ) -> Result<TypedExpr, String> {
        match self.decision(pp) {
            Some(Decision::Field { record }) => self.lower_projection(pp, &record, vec![base]),
            _ => Err(format!(
                "{}:{}: cannot determine the type for `{}`",
                pp.span.start.line,
                pp.span.start.column,
                field_name(pp)
            )),
        }
    }

    /// `{ f := v, g $= h } target`: rebuild the value with its record's constructor.
    pub(super) fn lower_update(
        &mut self,
        rec: &CstNode,
        target: FrontendExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(Decision::Update { record }) = self.decision(rec) else {
            let first = rec
                .find_first("FieldUpdate")
                .and_then(|f| f.child_rule("Name"))
                .map(clean_idr_name)
                .unwrap_or_default();
            return Err(format!(
                "{}:{}: cannot determine the type for `{first}`",
                rec.span.start.line, rec.span.start.column
            ));
        };
        let t = self.tables.clone();
        let r = t
            .records
            .get(&record)
            .ok_or_else(|| format!("unknown record `{record}`"))?;
        let tv = self.fresh.fresh("_upd");
        let binds: Vec<String> = (0..r.fields.len())
            .map(|i| self.fresh.fresh(&format!("_uf{i}")))
            .collect();
        let mut fields: Vec<FrontendExpr> = binds.iter().map(var).collect();
        for fu in rec.child_rules("FieldUpdate") {
            let Some(n) = fu.child_rule("Name") else {
                continue;
            };
            let f = clean_idr_name(n);
            let Some(i) = r.field_index(&f) else {
                return Err(format!(
                    "{}:{}: `{f}` is not a field of `{record}`",
                    n.span.start.line, n.span.start.column
                ));
            };
            let Some(te) = fu.child_rule("TypeExpr") else {
                continue;
            };
            let v = self.lower_type_expr(te, env, scope)?.expr;
            fields[i] = if fu.has_token("$=") {
                call_closure(v, vec![var(&binds[i])])
            } else {
                v
            };
        }
        Ok(let_in(
            &tv,
            target,
            case_expr(
                var(&tv),
                vec![FrontendAlt {
                    tag: r.tag,
                    ctor_name: r.ctor_sym.clone(),
                    bindings: binds,
                    body: make_con(r.tag, r.ctor_sym.clone(), fields),
                }],
                None,
            ),
        ))
    }

    /// The projection functions of a record.
    pub(super) fn lower_record_decl(&mut self, ns: &ModulePath, rd: &CstNode) {
        let Some(name) = rd
            .child_rule("RecordBody")
            .and_then(|b| b.child_rule("DataTypeName"))
            .map(|n| n.collect_text().trim().to_owned())
        else {
            return;
        };
        let t = self.tables.clone();
        let Some(r) = t.records.get(&super::tables::qualified_name(ns, &name)) else {
            return;
        };
        let l = DictLayout {
            tag: r.tag,
            ctor: r.ctor_sym.clone(),
            arity: r.fields.len(),
        };
        for (i, sym) in r.proj_syms.iter().enumerate() {
            let p = self.fresh.fresh("_rec");
            let body = dict_field(var(&p), &l, i, &mut self.fresh);
            self.funcs.push(simple_fn(sym.clone(), true, vec![p], body));
        }
    }

    /// The default methods of an interface: functions that take the dictionary first.
    pub(super) fn lower_iface_defaults(
        &mut self,
        ns: &ModulePath,
        id: &CstNode,
    ) -> Result<(), String> {
        let t = self.tables.clone();
        let Some(name) = id
            .child_rule("IfaceBody")
            .and_then(|b| b.child_rule("Name"))
            .map(clean_idr_name)
        else {
            return Ok(());
        };
        let Some(info) = t
            .iface_names
            .get(&(ns.clone(), name))
            .and_then(|q| t.ifaces.get(q))
            .cloned()
        else {
            return Ok(());
        };
        let (_, defs) = iface_items(id);
        let mut groups: Vec<(String, Vec<&CstNode>)> = Vec::new();
        for d in defs {
            if let Some((h, _)) = clause_head_and_arity(d) {
                match groups.last_mut() {
                    Some((g, v)) if *g == h => v.push(d),
                    _ => groups.push((h, vec![d])),
                }
            }
        }
        for (m, clauses) in groups {
            let Some(i) = info.iface.methods.iter().position(|(n, _)| *n == m) else {
                continue;
            };
            let Some(sym) = info.defaults[i].clone() else {
                continue;
            };
            let k = explicit_arity(&info.iface.methods[i].1);
            self.lower_method_fn(&sym, &clauses, k, vec!["_dict0".to_owned()])?;
        }
        Ok(())
    }

    /// A function `sym(dicts..., args...)` from method clauses; `k` is the method's
    /// number of explicit arguments, used when the clauses take fewer.
    fn lower_method_fn(
        &mut self,
        sym: &str,
        clauses: &[&CstNode],
        k: usize,
        dicts: Vec<String>,
    ) -> Result<(), String> {
        let n = clauses
            .first()
            .and_then(|c| clause_head_and_arity(c))
            .map_or(0, |(_, a)| a);
        let prev = std::mem::replace(&mut self.dict_params, dicts.clone());
        let mut scope: BTreeSet<String> = dicts.iter().cloned().collect();
        let pvars: Vec<String> = (0..n)
            .map(|i| self.fresh.fresh(&format!("_{}_m{i}", clean_sym(sym))))
            .collect();
        scope.extend(pvars.iter().cloned());
        let (params, body) = if n < k && clauses.len() == 1 {
            let extra: Vec<String> = (n..k)
                .map(|i| self.fresh.fresh(&format!("_me{i}")))
                .collect();
            scope.extend(extra.iter().cloned());
            let body =
                self.lower_clause_applied(clauses[0], &pvars, &extra, &BTreeMap::new(), &scope)?;
            let mut ps = pvars;
            ps.extend(extra);
            (ps, body)
        } else {
            let body = self.lower_clause_list(clauses, &pvars, &[], &BTreeMap::new(), &scope)?;
            (pvars, body)
        };
        self.dict_params = prev;
        let mut full = dicts;
        full.extend(params);
        self.funcs.push(simple_fn(sym.to_owned(), true, full, body));
        Ok(())
    }

    /// One clause whose right-hand side is applied to `extra` more arguments (`sh = show`
    /// for `sh : a -> String`), in the environment `outer_env`.
    pub(super) fn lower_clause_applied(
        &mut self,
        clause: &CstNode,
        pvars: &[String],
        extra: &[String],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let ca = clause.child_rule("ClauseAt").ok_or("clause")?;
        let rhs = ca.child_rule("ParseRHS").ok_or("clause")?;
        let pats = self.extract_clause_arg_pats(ca)?;
        let mut env = outer_env.clone();
        for (p, v) in pats.iter().zip(pvars) {
            if let mimoid_lang_common::ast_kit::Pat::Var(raw) = p {
                env.insert(
                    raw.clone(),
                    Binding::Val {
                        var: v.clone(),
                        is_float: false,
                    },
                );
            }
        }
        if let Some(wb) = rhs.child_rule("WhereBlock")
            && let Some(blk) = wb
                .child_rule("BlockAfter")
                .or_else(|| wb.find_first("Block"))
        {
            env = self.lower_local_decls_block(blk, &env, scope)?;
        }
        let extra_args: Vec<TypedExpr> = extra.iter().map(|v| TypedExpr::scalar(var(v))).collect();
        let Some(te) = rhs.child_rule("TypeExpr") else {
            return Ok(mimoid_lang_common::ir::unit());
        };
        if let Some(ae) = te
            .child_rule("Expr")
            .and_then(|e| e.child_rule("OpExpr"))
            .and_then(|o| o.child_rule("OpExprBase"))
            .filter(|o| o.child_rule("OpTail").is_none())
            .and_then(|o| o.child_rule("AppExpr"))
            .filter(|a| a.child_rule("SimpleExpr").is_some())
        {
            return Ok(self.lower_app_expr_extra(ae, &env, scope, extra_args)?.expr);
        }
        let f = self.lower_type_expr(te, &env, scope)?.expr;
        Ok(call_closure(
            f,
            extra_args.into_iter().map(|a| a.expr).collect(),
        ))
    }

    /// An implementation: a function from the context dictionaries to the dictionary.
    pub(super) fn lower_impl_decl(
        &mut self,
        ns: &ModulePath,
        idecl: &CstNode,
        index: usize,
    ) -> Result<(), String> {
        let t = self.tables.clone();
        let Some(h) = impl_header(idecl) else {
            return Ok(());
        };
        let sym = impl_symbol(ns, index, h.named.as_deref());
        let Some(inst) = t.instances.iter().find(|i| i.symbol == sym).cloned() else {
            return Ok(());
        };
        let Some(info): Option<IfaceInfo> = t.ifaces.get(&inst.iface).cloned() else {
            return Ok(());
        };
        let dicts: Vec<String> = (0..inst.context.len())
            .map(|i| format!("_dict{i}"))
            .collect();
        let prev = std::mem::replace(&mut self.dict_params, dicts.clone());
        let mut fields = Vec::new();
        if let Some(Decision::Dicts(ds)) = self.decision(idecl) {
            for d in &ds {
                fields.push(self.lower_dict_expr(d));
            }
        }
        let defs = impl_defs(h.body);
        let self_dict = app(sym.clone(), dicts.iter().map(var).collect());
        for (i, (m, mty)) in info.iface.methods.iter().enumerate() {
            let k = explicit_arity(mty);
            let msym = format!("{sym}__{}", clean_sym(m));
            match defs.iter().find(|(n, _)| n == m) {
                Some((_, clauses)) => {
                    let n = clause_head_and_arity(clauses[0]).map_or(0, |(_, a)| a);
                    if n == 0 && (k == 0 || clauses.len() > 1) {
                        let scope: BTreeSet<String> = dicts.iter().cloned().collect();
                        let v =
                            self.lower_clause_list(clauses, &[], &[], &BTreeMap::new(), &scope)?;
                        fields.push(v);
                    } else {
                        self.lower_method_fn(&msym, clauses, k, dicts.clone())?;
                        self.dict_params = dicts.clone();
                        fields.push(closure(msym, dicts.iter().map(var).collect()));
                    }
                }
                None => match info.defaults.get(i).cloned().flatten() {
                    Some(dsym) if k > 0 => {
                        let args: Vec<String> = (0..k)
                            .map(|j| self.fresh.fresh(&format!("_da{j}")))
                            .collect();
                        let mut call = vec![self_dict.clone()];
                        call.extend(args.iter().map(var));
                        let mut params = dicts.clone();
                        params.extend(args);
                        self.funcs
                            .push(simple_fn(msym.clone(), true, params, app(dsym, call)));
                        fields.push(closure(msym, dicts.iter().map(var).collect()));
                    }
                    _ => {
                        self.dict_params = prev;
                        return Err(format!(
                            "{}:{}: missing method `{m}` of `{}`",
                            idecl.span.start.line, idecl.span.start.column, info.iface.name
                        ));
                    }
                },
            }
        }
        self.dict_params = prev;
        self.funcs.push(simple_fn(
            sym,
            true,
            dicts,
            make_con(info.tag, info.ctor_sym.clone(), fields),
        ));
        Ok(())
    }

    /// Register the constructors of records and interface dictionaries (pass 1).
    pub(super) fn register_record_and_iface(&mut self, ns: &ModulePath, td: &CstNode) {
        if let Some(rd) = td.child_rule("RecordDecl")
            && let Some(name) = rd
                .child_rule("RecordBody")
                .and_then(|b| b.child_rule("DataTypeName"))
                .map(|n| n.collect_text().trim().to_owned())
        {
            let public = rd
                .child_rule("DataVisOpt")
                .and_then(|v| v.child_rule("VisOption"))
                .is_some_and(|v| v.has_token("public"));
            let arity = record_fields(rd).len();
            self.register_ctor(ns, record_ctor_name(rd, &name), arity, public);
        } else if let Some(id) = td.child_rule("IfaceDecl")
            && let Some(body) = id.child_rule("IfaceBody")
            && let Some(name) = body.child_rule("Name").map(clean_idr_name)
        {
            let mut supers = 0;
            let mut cur = body.child_rule("Constraints");
            while let Some(c) = cur {
                if c.child_rule("AppExpr").is_some() {
                    supers += 1;
                }
                cur = c.child_rule("Constraints");
            }
            let (claims, _) = iface_items(id);
            let public = super::tables::is_exported(id);
            self.register_ctor(ns, format!("__dict{name}"), supers + claims.len(), public);
        }
    }

    /// The dictionary arguments of the top-level function `sym`.
    pub(super) fn dict_params_of(&self, sym: &str) -> Vec<String> {
        let n = self
            .tables
            .fn_types
            .get(sym)
            .map_or(0, |f| f.constraints.len());
        (0..n).map(|i| format!("_dict{i}")).collect()
    }

    /// The dictionaries a call of a constrained function at `nm` passes first.
    pub(super) fn decided_dicts(&mut self, nm: &CstNode) -> Vec<FrontendExpr> {
        match self.decision(nm) {
            Some(Decision::Dicts(ds)) => ds.iter().map(|d| self.lower_dict_expr(d)).collect(),
            _ => Vec::new(),
        }
    }

    /// Which explicit arguments of the top-level function `sym` are erased (type
    /// arguments and `0` arguments), for a declared type with binders (ADR 0057).
    pub(super) fn erasure_mask(&self, sym: &str) -> Option<Vec<bool>> {
        erasure_mask_of(&self.tables.fn_types.get(sym)?.ty)
    }

    /// A call of `sym` with the arguments `args` (`total` in all, `mask` marking the
    /// erased ones): the erased arguments are dropped; with fewer arguments, a closure
    /// takes the rest.
    pub(super) fn masked_call(
        &mut self,
        sym: &str,
        args: Vec<FrontendExpr>,
        total: usize,
        mask: &[bool],
    ) -> FrontendExpr {
        let erased = |i: usize| mask.get(i).copied().unwrap_or(false);
        if args.len() >= total {
            let mut kept = Vec::new();
            let mut rest = Vec::new();
            for (i, a) in args.into_iter().enumerate() {
                if i >= total {
                    rest.push(a);
                } else if !erased(i) {
                    kept.push(a);
                }
            }
            let call = app(sym.to_owned(), kept);
            return if rest.is_empty() {
                call
            } else {
                call_closure(call, rest)
            };
        }
        let pap = self.fresh.fresh(&format!("_pap_{sym}"));
        let sup: Vec<String> = args.iter().map(|_| self.fresh.fresh("_ps")).collect();
        let rem: Vec<String> = (args.len()..total)
            .map(|_| self.fresh.fresh("_pa"))
            .collect();
        let all: Vec<&String> = sup.iter().chain(rem.iter()).collect();
        let call_args = all
            .iter()
            .enumerate()
            .filter(|(i, _)| !erased(*i))
            .map(|(_, v)| var(*v))
            .collect();
        let mut params = sup.clone();
        params.extend(rem);
        self.funcs.push(simple_fn(
            pap.clone(),
            false,
            params,
            app(sym.to_owned(), call_args),
        ));
        let mut res = closure(pap, sup.iter().map(var).collect());
        for (v, e) in sup.into_iter().zip(args).rev() {
            res = let_in(v, e, res);
        }
        res
    }
}

/// The erased explicit arguments of a declared type: `(a : Type)`, `(f : Type -> Type)`
/// and `(0 n : T)`. `None` for a type without binders, which keeps the arity of its
/// arrows.
pub(super) fn erasure_mask_of(t: &Ty) -> Option<Vec<bool>> {
    fn is_type(t: &Ty) -> bool {
        match t {
            Ty::Con(c) => c == "Type",
            Ty::Pi { cod, .. } => is_type(cod),
            _ => false,
        }
    }
    let mut mask = Vec::new();
    let mut binders = false;
    let mut cur = t;
    while let Ty::Pi {
        name,
        implicit,
        quantity,
        dom,
        cod,
    } = cur
    {
        if *implicit {
            binders = true;
        } else {
            binders |= name.is_some();
            mask.push(*quantity == mimoid_lang_common::types::Quantity::Zero || is_type(dom));
        }
        cur = cod;
    }
    binders.then_some(mask)
}
