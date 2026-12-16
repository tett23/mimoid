//! Bidirectional type checking of Idris 2 definitions against their declared types
//! (ADR 0057).
//!
//! The checker reads the body of every top-level definition, implementation method and
//! default method, and records for the lowering what only types decide: which record a
//! field projection or update belongs to, which dictionary a method call or a constrained
//! function takes. Expressions it cannot type get `Ty::Undetermined` and are lowered as
//! before; a decision that needs a type it could not determine is an error.

use super::tables::{FnType, Tables, impl_defs, impl_header, impl_symbol, simple_name, tuple_ty};
use super::{LowerCtx, Resolved, clause_head_and_arity, clean_idr_name, split_qualified};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{
    Constraint, Dict, ResolveError, Subst, Ty, resolve_in, resolve_named, unify,
};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::rc::Rc;

/// What the lowering does at a node, keyed by the node's start offset.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Decision {
    /// A projection of the field of the record type `record`.
    Field { record: String },
    /// A method of an interface, taken from `dict`.
    Method {
        iface: String,
        index: usize,
        dict: Dict,
    },
    /// A function with constraints: the dictionaries it takes first.
    Dicts(Vec<Dict>),
    /// A record update of the record type `record`.
    Update { record: String },
}

pub(super) type Decisions = BTreeMap<usize, Decision>;

#[derive(Clone, Debug)]
enum Local {
    Mono(Ty),
    Poly(FnType),
}

type Env = BTreeMap<String, Local>;

#[derive(Clone, Debug)]
enum Pending {
    Field {
        key: usize,
        pos: (usize, usize),
        field: String,
        arg: Ty,
        result: Ty,
    },
    Update {
        key: usize,
        pos: (usize, usize),
        fields: Vec<String>,
        arg: Ty,
    },
    Method {
        key: usize,
        pos: (usize, usize),
        name: String,
        iface: String,
        index: usize,
        args: Vec<Ty>,
        named: Option<String>,
    },
    Call {
        key: usize,
        pos: (usize, usize),
        name: String,
        constraints: Vec<Constraint>,
        named: Vec<Option<String>>,
    },
    Supers {
        key: usize,
        pos: (usize, usize),
        constraints: Vec<Constraint>,
    },
}

/// The state of checking one definition.
struct Tc {
    s: Subst,
    givens: Vec<Constraint>,
    pending: Vec<Pending>,
    lit_metas: Vec<u32>,
    list_metas: Vec<u32>,
    decided: Vec<(usize, Decision)>,
    t: Rc<Tables>,
    gadt_refined: bool,
}

impl Tc {
    fn new(t: Rc<Tables>, givens: Vec<Constraint>) -> Self {
        Self {
            s: Subst::new(),
            givens,
            pending: Vec::new(),
            lit_metas: Vec::new(),
            list_metas: Vec::new(),
            decided: Vec::new(),
            t,
            gadt_refined: false,
        }
    }

    fn fresh(&mut self) -> Ty {
        self.s.fresh()
    }

    fn lit(&mut self) -> Ty {
        let m = self.s.fresh();
        if let Ty::Meta(x) = m {
            self.lit_metas.push(x);
        }
        m
    }

    /// `f a`, where `f` is a fresh container (List, Vect n, ...) that defaults to List.
    fn listy(&mut self, elem: Ty) -> Ty {
        let f = self.s.fresh();
        if let Ty::Meta(x) = f {
            self.list_metas.push(x);
        }
        Ty::app(f, elem)
    }

    fn check_ty_at(&mut self, node: &CstNode, expected: &Ty, actual: &Ty) -> Result<(), String> {
        let mut exp = self.s.shallow(expected);
        let mut act = self.s.shallow(actual);
        if !matches!(exp, Ty::Pi { implicit: true, .. }) {
            act = self.skip_implicits(act);
            return self.unify_at(node, expected, &act);
        }
        if !matches!(act, Ty::Pi { implicit: true, .. }) {
            while let Ty::Pi {
                implicit: true,
                cod,
                ..
            } = exp
            {
                exp = self.s.shallow(&cod);
            }
            return self.unify_at(node, &exp, &act);
        }
        self.unify_at(node, expected, actual)
    }

    fn unify_at(&mut self, node: &CstNode, expected: &Ty, actual: &Ty) -> Result<(), String> {
        if unify(&mut self.s, expected, actual).is_ok() {
            return Ok(());
        }
        let e = self.s.apply(expected);
        let a = self.s.apply(actual);
        if has_unevaluated_type(&e)
            || has_unevaluated_type(&a)
            || (self.gadt_refined && (has_var(&e) || has_var(&a)))
        {
            return Ok(());
        }
        Err(format!(
            "{}:{}: type mismatch: expected `{}`, found `{}`",
            node.span.start.line, node.span.start.column, e, a
        ))
    }

    /// Instantiate a declared type: its free variables and leading implicit binders become
    /// fresh metavariables.
    fn instantiate(&mut self, f: &FnType) -> (Ty, Vec<Constraint>) {
        self.instantiate_keeping(f, &[])
    }

    /// `instantiate`, keeping the variables `keep` as they are. A binder whose name a
    /// constraint mentions (`(0 t : Type)` with `Show t`, ADR 0062) is instantiated like a
    /// free variable, so that the constraint follows the argument's type.
    fn instantiate_keeping(&mut self, f: &FnType, keep: &[String]) -> (Ty, Vec<Constraint>) {
        let mut cvars = Vec::new();
        for c in &f.constraints {
            for a in &c.args {
                a.free_vars(&mut cvars);
            }
        }
        let fty = unbind(&f.ty, &cvars);
        let mut vars = Vec::new();
        fty.free_vars(&mut vars);
        for v in cvars {
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        let f = &FnType {
            ty: fty,
            constraints: f.constraints.clone(),
        };
        let map: BTreeMap<String, Ty> = vars
            .into_iter()
            .filter(|v| !keep.contains(v))
            .map(|v| (v, self.s.fresh()))
            .collect();
        let ty = self.skip_implicits(f.ty.subst_vars(&map));
        let cs = f
            .constraints
            .iter()
            .map(|c| Constraint {
                iface: c.iface.clone(),
                args: c.args.iter().map(|a| a.subst_vars(&map)).collect(),
            })
            .collect();
        (ty, cs)
    }

    /// Instantiate leading implicit binders with fresh metavariables.
    fn skip_implicits(&mut self, mut ty: Ty) -> Ty {
        loop {
            match self.s.shallow(&ty) {
                Ty::Pi {
                    implicit: true,
                    name,
                    cod,
                    ..
                } => {
                    ty = match name {
                        Some(n) => {
                            let m = self.s.fresh();
                            cod.subst_vars(&BTreeMap::from([(n, m)]))
                        }
                        None => *cod,
                    };
                }
                other => return other,
            }
        }
    }

    /// Split a function type for one explicit argument: `(dom, cod)`. A dependent binder
    /// is replaced by `Undetermined` in the codomain.
    fn split_arrow(&mut self, ty: &Ty) -> (Ty, Ty) {
        let ty = self.skip_implicits(ty.clone());
        match ty {
            Ty::Pi { name, dom, cod, .. } => {
                let cod = match name {
                    Some(n) => cod.subst_vars(&BTreeMap::from([(n, Ty::Undetermined)])),
                    None => *cod,
                };
                (*dom, cod)
            }
            Ty::Meta(_) => {
                let d = self.s.fresh();
                let c = self.s.fresh();
                let _ = unify(&mut self.s, &ty, &Ty::arrow(d.clone(), c.clone()));
                (d, c)
            }
            _ => (Ty::Undetermined, Ty::Undetermined),
        }
    }
}

/// The head types of an implementation with its variables replaced by fresh
/// metavariables of `s`.
fn freshen(s: &mut Subst, head: &[Ty]) -> Vec<Ty> {
    let mut vars = Vec::new();
    for h in head {
        h.free_vars(&mut vars);
    }
    let map: BTreeMap<String, Ty> = vars.into_iter().map(|v| (v, s.fresh())).collect();
    head.iter().map(|h| h.subst_vars(&map)).collect()
}

/// Determining parameters (ADR 0062 `I5`, `I6`): a pending constraint of an interface with
/// determining parameters chooses its implementation by the types at those positions only,
/// and takes the types at the other positions from it. A given constraint with the same
/// types there is chosen first. Two implementations that fit are ambiguous where the
/// constraint is used.
fn improve_determining(tc: &mut Tc) -> Result<(), String> {
    let t = tc.t.clone();
    let items: Vec<((usize, usize), Constraint)> = tc
        .pending
        .iter()
        .flat_map(|p| match p {
            Pending::Method {
                pos,
                iface,
                args,
                named: None,
                ..
            } => vec![(
                *pos,
                Constraint {
                    iface: iface.clone(),
                    args: args.clone(),
                },
            )],
            Pending::Call {
                pos,
                constraints,
                named,
                ..
            } => constraints
                .iter()
                .enumerate()
                .filter(|(i, _)| named.get(*i).cloned().flatten().is_none())
                .map(|(_, c)| (*pos, c.clone()))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    for (pos, c) in items {
        let Some(info) = t.ifaces.get(&c.iface) else {
            continue;
        };
        let det: BTreeSet<usize> = info.determining.iter().copied().collect();
        if det.is_empty() {
            continue;
        }
        let args: Vec<Ty> = c.args.iter().map(|a| tc.s.apply(a)).collect();
        let det_args: Vec<&Ty> = args
            .iter()
            .enumerate()
            .filter(|(i, _)| det.contains(i))
            .map(|(_, a)| a)
            .collect();
        if det_args.len() != det.len()
            || det_args
                .iter()
                .any(|a| a.has_metas() || a.has_undetermined())
        {
            continue;
        }
        let given = tc
            .givens
            .iter()
            .find(|g| {
                g.iface == c.iface
                    && det
                        .iter()
                        .all(|&i| g.args.get(i).map(|x| tc.s.apply(x)).as_ref() == args.get(i))
            })
            .cloned();
        if let Some(g) = given {
            for (a, b) in args.iter().zip(&g.args) {
                let _ = unify(&mut tc.s, a, b);
            }
            continue;
        }
        let fits: Vec<_> = t
            .instances
            .iter()
            .filter(|i| i.named.is_none() && i.iface == c.iface)
            .filter(|i| {
                let mut s2 = tc.s.clone();
                let head = freshen(&mut s2, &i.head);
                head.len() == args.len()
                    && det
                        .iter()
                        .all(|&k| unify(&mut s2, &head[k], &args[k]).is_ok())
            })
            .collect();
        match fits.as_slice() {
            [] => {}
            [one] => {
                let head = freshen(&mut tc.s, &one.head);
                for (h, a) in head.iter().zip(&args) {
                    let _ = unify(&mut tc.s, h, a);
                }
            }
            _ => {
                let short = c.iface.rsplit('.').next().unwrap_or(&c.iface);
                let tys: Vec<String> = det_args.iter().map(ToString::to_string).collect();
                return Err(format!(
                    "{}:{}: ambiguous implementation of `{short}` for `{}`",
                    pos.0,
                    pos.1,
                    tys.join(" ")
                ));
            }
        }
    }
    Ok(())
}

/// `ty` with the binders named in `names` made anonymous.
fn unbind(ty: &Ty, names: &[String]) -> Ty {
    match ty {
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone().filter(|n| !names.contains(n)),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(unbind(dom, names)),
            cod: Box::new(unbind(cod, names)),
        },
        other => other.clone(),
    }
}

/// `f` without the leading binders that hold the first `k` explicit arguments, and the
/// names those binders bound.
fn drop_explicit(f: &FnType, k: usize) -> (FnType, Vec<String>) {
    let mut ty = f.ty.clone();
    let mut names = Vec::new();
    let mut left = k;
    while left > 0 {
        let Ty::Pi {
            name,
            implicit,
            cod,
            ..
        } = ty
        else {
            break;
        };
        names.extend(name);
        if !implicit {
            left -= 1;
        }
        ty = *cod;
    }
    (
        FnType {
            ty,
            constraints: f.constraints.clone(),
        },
        names,
    )
}

fn pos(n: &CstNode) -> (usize, usize) {
    (n.span.start.line, n.span.start.column)
}

fn key(n: &CstNode) -> usize {
    n.span.start.offset
}

fn int() -> Ty {
    Ty::con("Int")
}

fn string() -> Ty {
    Ty::con("String")
}

fn bool_ty() -> Ty {
    Ty::con("Bool")
}

fn io(t: Ty) -> Ty {
    Ty::app(Ty::con("IO"), t)
}

/// The fields of a `(.f)` or `(.f.g)` section name.
fn section_fields(raw: &str) -> Option<Vec<String>> {
    let t = raw.trim();
    let inner = t.strip_prefix('(')?.strip_suffix(')')?.trim();
    let inner = inner.strip_prefix('.')?;
    let fs: Vec<String> = inner.split('.').map(|f| f.trim().to_owned()).collect();
    fs.iter().all(|f| !f.is_empty()).then_some(fs)
}

impl LowerCtx {
    /// Check every definition of the program and record the lowering's decisions.
    pub(super) fn check_program(
        &mut self,
        top_decls: &[(ModulePath, &CstNode)],
    ) -> Result<Decisions, String> {
        let mut decisions = Decisions::new();
        let t = self.tables.clone();
        let mut idx = 0;
        let mut impl_index = 0;
        while idx < top_decls.len() {
            let (ns, td) = &top_decls[idx];
            self.cur_ns = ns.clone();
            if let Some(def) = td.child_rule("Definition")
                && let Some((head, _)) = clause_head_and_arity(def)
            {
                let mut group = vec![def];
                idx += 1;
                while idx < top_decls.len() {
                    let (ns2, td2) = &top_decls[idx];
                    if ns2 == ns
                        && let Some(def2) = td2.child_rule("Definition")
                        && clause_head_and_arity(def2).is_some_and(|(h, _)| h == head)
                    {
                        group.push(def2);
                        idx += 1;
                    } else {
                        break;
                    }
                }
                let sym = qualified_symbol(ns, &head);
                let fty = t.fn_types.get(&sym).cloned();
                let is_type_def = t.type_defs.contains_key(&(ns.clone(), head.clone()));
                if !is_type_def {
                    let givens = fty
                        .as_ref()
                        .map(|f| f.constraints.clone())
                        .unwrap_or_default();
                    let mut tc = Tc::new(t.clone(), givens);
                    // The block parameters are in scope in the clauses (ADR 0062).
                    self.enter_blocks(&sym);
                    let (ty, env) = block_scope(fty.map(|f| f.ty), &self.cur_params());
                    let checked: Result<(), String> = group
                        .iter()
                        .try_for_each(|c| self.tc_clause(&mut tc, c, ty.clone(), &env))
                        .and_then(|()| self.tc_finish(&mut tc, &mut decisions));
                    self.cur_blocks.clear();
                    checked?;
                }
                continue;
            }
            if let Some(idecl) = td.child_rule("ImplDecl") {
                self.tc_impl(idecl, ns, impl_index, &mut decisions)?;
                impl_index += 1;
            } else if let Some(id) = td.child_rule("IfaceDecl") {
                self.tc_iface_defaults(id, ns, &mut decisions)?;
            }
            idx += 1;
        }
        self.cur_ns = self.module_path.clone();
        Ok(decisions)
    }

    fn tc_impl(
        &mut self,
        idecl: &CstNode,
        ns: &ModulePath,
        index: usize,
        decisions: &mut Decisions,
    ) -> Result<(), String> {
        let t = self.tables.clone();
        let Some(h) = impl_header(idecl) else {
            return Ok(());
        };
        let sym = impl_symbol(ns, index, h.named.as_deref());
        let Some(inst) = t.instances.iter().find(|i| i.symbol == sym).cloned() else {
            return Ok(());
        };
        let Some(info) = t.ifaces.get(&inst.iface).cloned() else {
            return Ok(());
        };
        let binds: BTreeMap<String, Ty> = info
            .iface
            .params
            .iter()
            .cloned()
            .zip(inst.head.clone())
            .collect();
        // The parent dictionaries.
        let mut tc = Tc::new(t.clone(), inst.context.clone());
        tc.pending.push(Pending::Supers {
            key: key(idecl),
            pos: pos(idecl),
            constraints: info
                .iface
                .supers
                .iter()
                .map(|c| Constraint {
                    iface: c.iface.clone(),
                    args: c.args.iter().map(|a| a.subst_vars(&binds)).collect(),
                })
                .collect(),
        });
        self.tc_finish(&mut tc, decisions)?;
        for (m, clauses) in impl_defs(h.body) {
            let Some((_, mty)) = info.iface.methods.iter().find(|(n, _)| *n == m) else {
                return Err(format!(
                    "{}:{}: `{m}` is not a method of `{}`",
                    clauses[0].span.start.line, clauses[0].span.start.column, info.iface.name
                ));
            };
            let mut tc = Tc::new(t.clone(), inst.context.clone());
            let ty = mty.subst_vars(&binds);
            for c in &clauses {
                self.tc_clause(&mut tc, c, Some(ty.clone()), &Env::new())?;
            }
            self.tc_finish(&mut tc, decisions)?;
        }
        Ok(())
    }

    fn tc_iface_defaults(
        &mut self,
        id: &CstNode,
        ns: &ModulePath,
        decisions: &mut Decisions,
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
        let (_, defs) = super::tables::iface_items(id);
        let given = Constraint {
            iface: info.iface.name.clone(),
            args: info.iface.params.iter().map(|p| Ty::var(p)).collect(),
        };
        for def in defs {
            let Some((m, _)) = clause_head_and_arity(def) else {
                continue;
            };
            let Some((_, mty)) = info.iface.methods.iter().find(|(n, _)| *n == m) else {
                continue;
            };
            let mut tc = Tc::new(t.clone(), vec![given.clone()]);
            self.tc_clause(&mut tc, def, Some(mty.clone()), &Env::new())?;
            self.tc_finish(&mut tc, decisions)?;
        }
        Ok(())
    }

    /// Settle the pending decisions of one definition: default literal and list types,
    /// choose records, then resolve the constraints.
    fn tc_finish(&mut self, tc: &mut Tc, decisions: &mut Decisions) -> Result<(), String> {
        loop {
            let before = tc.pending.len();
            let pending = std::mem::take(&mut tc.pending);
            for p in pending {
                let record = matches!(p, Pending::Field { .. } | Pending::Update { .. });
                if !record || !self.try_settle_record(tc, &p, false)? {
                    tc.pending.push(p);
                }
            }
            if tc.pending.len() == before {
                break;
            }
        }
        for m in tc.list_metas.clone() {
            if tc.s.get(m).is_none() {
                let _ = unify(&mut tc.s, &Ty::Meta(m), &Ty::con("List"));
            }
        }
        for m in tc.lit_metas.clone() {
            if tc.s.get(m).is_none() {
                let _ = unify(&mut tc.s, &Ty::Meta(m), &int());
            }
        }
        improve_determining(tc)?;
        let pending = std::mem::take(&mut tc.pending);
        for p in &pending {
            if matches!(p, Pending::Field { .. } | Pending::Update { .. }) {
                self.try_settle_record(tc, p, true)?;
            }
        }
        decisions.extend(std::mem::take(&mut tc.decided));
        let interfaces = tc.t.interfaces();
        for p in pending {
            match p {
                Pending::Method {
                    key,
                    pos,
                    name,
                    iface,
                    index,
                    args,
                    named,
                } => {
                    let c = Constraint {
                        iface: iface.clone(),
                        args,
                    };
                    let dict =
                        self.tc_resolve(tc, &interfaces, &c, named.as_deref(), pos, &name)?;
                    decisions.insert(key, Decision::Method { iface, index, dict });
                }
                Pending::Call {
                    key,
                    pos,
                    name,
                    constraints,
                    named,
                } => {
                    let mut ds = Vec::new();
                    for (i, c) in constraints.iter().enumerate() {
                        let n = named.get(i).cloned().flatten();
                        ds.push(self.tc_resolve(tc, &interfaces, c, n.as_deref(), pos, &name)?);
                    }
                    decisions.insert(key, Decision::Dicts(ds));
                }
                Pending::Supers {
                    key,
                    pos,
                    constraints,
                } => {
                    let mut ds = Vec::new();
                    for c in &constraints {
                        ds.push(self.tc_resolve(tc, &interfaces, c, None, pos, &c.iface)?);
                    }
                    decisions.insert(key, Decision::Dicts(ds));
                }
                Pending::Field { .. } | Pending::Update { .. } => {}
            }
        }
        Ok(())
    }

    fn tc_resolve(
        &self,
        tc: &Tc,
        interfaces: &BTreeMap<String, mimoid_lang_common::types::Interface>,
        c: &Constraint,
        named: Option<&str>,
        (line, col): (usize, usize),
        name: &str,
    ) -> Result<Dict, String> {
        let r = match named {
            Some(n) => resolve_named(&tc.t.instances, interfaces, &tc.givens, &tc.s, n, c),
            None => resolve_in(&tc.t.instances, interfaces, &tc.givens, &tc.s, c),
        };
        r.map_err(|e| match e {
            ResolveError::NoInstance(c) => {
                let iface = c.iface.rsplit('.').next().unwrap_or(&c.iface).to_owned();
                let tys: Vec<String> = c.args.iter().map(ToString::to_string).collect();
                format!(
                    "{line}:{col}: no implementation of `{iface}` for `{}`",
                    tys.join(" ")
                )
            }
            ResolveError::Undetermined(_) => {
                format!("{line}:{col}: cannot determine the type for `{name}`")
            }
            ResolveError::UnknownNamed(n) => {
                format!("{line}:{col}: no implementation named `{n}`")
            }
        })
    }

    /// Choose the record of a pending projection or update; with `last`, an undetermined
    /// choice is an error. Returns whether `p` is settled (or not a record decision).
    fn try_settle_record(&mut self, tc: &mut Tc, p: &Pending, last: bool) -> Result<bool, String> {
        match p {
            Pending::Field {
                key,
                pos,
                field,
                arg,
                result,
            } => {
                let Some(rec) = choose_record(tc, arg, std::slice::from_ref(field)) else {
                    if last {
                        return Err(format!(
                            "{}:{}: cannot determine the type for `{field}`",
                            pos.0, pos.1
                        ));
                    }
                    return Ok(false);
                };
                let fty = self.instantiate_field(tc, &rec, field, arg);
                let _ = unify(&mut tc.s, result, &fty);
                tc.decided.push((*key, Decision::Field { record: rec }));
                Ok(true)
            }
            Pending::Update {
                key,
                pos,
                fields,
                arg,
            } => {
                let Some(rec) = choose_record(tc, arg, fields) else {
                    if last {
                        return Err(format!(
                            "{}:{}: cannot determine the type for `{}`",
                            pos.0,
                            pos.1,
                            fields.first().cloned().unwrap_or_default()
                        ));
                    }
                    return Ok(false);
                };
                if let Some(r) = tc.t.records.get(&rec).cloned() {
                    let map: BTreeMap<String, Ty> =
                        r.params.iter().map(|p| (p.clone(), tc.fresh())).collect();
                    let _ = unify(&mut tc.s, arg, &r.ty().subst_vars(&map));
                }
                tc.decided.push((*key, Decision::Update { record: rec }));
                Ok(true)
            }
            _ => Ok(true),
        }
    }

    /// Unify `arg` with record `rec` (fresh parameters) and return the type of `field`.
    fn instantiate_field(&mut self, tc: &mut Tc, rec: &str, field: &str, arg: &Ty) -> Ty {
        let Some(r) = tc.t.records.get(rec).cloned() else {
            return Ty::Undetermined;
        };
        let map: BTreeMap<String, Ty> = r.params.iter().map(|p| (p.clone(), tc.fresh())).collect();
        let _ = unify(&mut tc.s, arg, &r.ty().subst_vars(&map));
        r.fields
            .iter()
            .find(|(n, _)| n == field)
            .map_or(Ty::Undetermined, |(_, t)| t.subst_vars(&map))
    }

    /// A projection of `field` from a value of type `arg` at `node`: decided now when the
    /// record is known, else pending. Returns the type of the field.
    fn tc_field(&mut self, tc: &mut Tc, node: &CstNode, field: &str, arg: Ty) -> Ty {
        let result = tc.fresh();
        let p = Pending::Field {
            key: key(node),
            pos: pos(node),
            field: field.to_owned(),
            arg,
            result: result.clone(),
        };
        if !matches!(self.try_settle_record(tc, &p, false), Ok(true)) {
            tc.pending.push(p);
        }
        result
    }

    // ----- clauses and local definitions -----

    /// Check one clause `f p1 ... pn = rhs` against the declared type `ty` (None:
    /// undeclared).
    fn tc_clause(
        &mut self,
        tc: &mut Tc,
        def: &CstNode,
        ty: Option<Ty>,
        env: &Env,
    ) -> Result<(), String> {
        let Some(ca) = def.child_rule("ClauseAt") else {
            return Ok(());
        };
        let Some(rhs) = ca.child_rule("ParseRHS") else {
            return Ok(());
        };
        let prev_gadt = tc.gadt_refined;
        tc.gadt_refined = false;
        let mut env = env.clone();
        let mut cur = ty.unwrap_or(Ty::Undetermined);
        // Rigid: leading implicit binders of the declared type stay variables.
        while let Ty::Pi {
            implicit: true,
            cod,
            ..
        } = cur
        {
            cur = *cod;
        }
        if let Some(ae) = ca
            .child_rule("OpExpr")
            .and_then(|o| o.child_rule("OpExprBase"))
            .and_then(|o| o.child_rule("AppExpr"))
        {
            for arg in ae.child_rules("ArgExpr") {
                if let Some(ba) = arg.child_rule("BraceArgs") {
                    bind_all(ba, &mut env);
                    tc.gadt_refined = true;
                    continue;
                }
                let Some(se) = arg.child_rule("SimpleExpr") else {
                    continue;
                };
                while let Ty::Pi {
                    implicit: true,
                    cod,
                    ..
                } = cur.clone()
                {
                    cur = *cod;
                }
                let (dom, cod) = match cur.clone() {
                    Ty::Pi { name, dom, cod, .. } => {
                        // A dependent binder: the pattern variable is the type variable.
                        let cod = match (&name, simple_name(se)) {
                            (Some(n), Some(pn)) if clean_idr_name(pn) != *n => cod.subst_vars(
                                &BTreeMap::from([(n.clone(), Ty::var(&clean_idr_name(pn)))]),
                            ),
                            _ => *cod,
                        };
                        (*dom, cod)
                    }
                    _ => (Ty::Undetermined, Ty::Undetermined),
                };
                self.tc_pat(tc, se, &dom, &mut env);
                cur = cod;
            }
        }
        while let Ty::Pi {
            implicit: true,
            cod,
            ..
        } = cur.clone()
        {
            cur = *cod;
        }
        if rhs.child_rule("TypeExpr").is_none() {
            tc.gadt_refined = prev_gadt;
            return Ok(());
        }
        if let Some(wb) = rhs.child_rule("WhereBlock")
            && let Some(blk) = wb
                .child_rule("BlockAfter")
                .or_else(|| wb.find_first("Block"))
        {
            env = self.tc_local_block(tc, blk, &env)?;
        }
        let res = if let Some(te) = rhs.child_rule("TypeExpr") {
            self.tc_check(tc, te, &cur, &env)
        } else {
            Ok(())
        };
        tc.gadt_refined = prev_gadt;
        res
    }

    /// Local declarations (`where`, `let` blocks): claims, then definitions.
    fn tc_local_block(&mut self, tc: &mut Tc, blk: &CstNode, env: &Env) -> Result<Env, String> {
        let mut env = env.clone();
        let tds: Vec<&CstNode> = if blk.kind == "TopDecl" {
            vec![blk]
        } else {
            blk.child_rules("TopDecl")
        };
        let t = tc.t.clone();
        let mut claims: BTreeMap<String, FnType> = BTreeMap::new();
        for td in &tds {
            if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let f = self.read_fn_type(tyd.child_rule("TypeExpr"), &t);
                for nm in tyd.child_rules("Name") {
                    claims.insert(clean_idr_name(nm), f.clone());
                }
            }
        }
        let mut groups: Vec<(String, Vec<&CstNode>)> = Vec::new();
        for td in &tds {
            if let Some(def) = td.child_rule("Definition")
                && let Some((head, _)) = clause_head_and_arity(def)
            {
                match groups.last_mut() {
                    Some((h, g)) if *h == head => g.push(def),
                    _ => groups.push((head, vec![def])),
                }
            }
        }
        for (head, _) in &groups {
            let local = match claims.get(head) {
                Some(f) => Local::Poly(f.clone()),
                None => Local::Mono(Ty::Undetermined),
            };
            env.insert(head.clone(), local);
        }
        for (head, group) in &groups {
            let ty = claims.get(head).map(|f| f.ty.clone());
            for c in group {
                self.tc_clause(tc, c, ty.clone(), &env)?;
            }
        }
        Ok(env)
    }

    // ----- patterns -----

    /// Bind the variables of a pattern, typed by `expected` where the pattern's
    /// constructors are known; otherwise `Undetermined`.
    fn tc_pat(&mut self, tc: &mut Tc, node: &CstNode, expected: &Ty, env: &mut Env) {
        match node.kind.as_str() {
            "SimpleExpr" => match node.child_rule("SimplerExpr") {
                Some(s) if node.child_rule("PostfixProj").is_none() => {
                    self.tc_pat(tc, s, expected, env);
                }
                _ => bind_all(node, env),
            },
            "OpExpr" => match node.child_rule("OpExprBase") {
                Some(b) => self.tc_pat(tc, b, expected, env),
                None => bind_all(node, env),
            },
            "Expr" | "TypeExpr" => match node
                .child_rule("OpExpr")
                .or_else(|| node.child_rule("Expr"))
            {
                Some(o) => self.tc_pat(tc, o, expected, env),
                None => bind_all(node, env),
            },
            "OpExprBase" => {
                let Some(ae) = node.child_rule("AppExpr") else {
                    return bind_all(node, env);
                };
                match node.child_rule("OpTail") {
                    None => self.tc_pat(tc, ae, expected, env),
                    Some(tail) => {
                        let iop = tail.child_rule("IOperator");
                        let is_cons = iop
                            .is_some_and(|o| o.collect_text().trim() == "::");
                        match (is_cons, tail.child_rule("Expr")) {
                            (true, Some(e)) => {
                                let user_cons = iop
                                    .and_then(|o| self.resolve_pat_ctor(o, "::").ok().flatten())
                                    .filter(|(sym, _)| sym != "Cons")
                                    .and_then(|(sym, _)| tc.t.ctor_types.get(&sym).cloned());
                                if let Some(cty) = user_cons {
                                    let cty = tc.instantiate(&cty).0;
                                    let (d1, c1) = tc.split_arrow(&cty);
                                    let (d2, res) = tc.split_arrow(&c1);
                                    self.tc_pat(tc, ae, &d1, env);
                                    self.tc_pat(tc, e, &d2, env);
                                    if unify(&mut tc.s, expected, &res).is_err() {
                                        tc.gadt_refined = true;
                                    }
                                } else {
                                    let elem = tc.fresh();
                                    let lst = tc.listy(elem.clone());
                                    if unify(&mut tc.s, expected, &lst).is_err() {
                                        tc.gadt_refined = true;
                                    }
                                    self.tc_pat(tc, ae, &elem, env);
                                    self.tc_pat(tc, e, &lst, env);
                                }
                            }
                            _ => bind_all(node, env),
                        }
                    }
                }
            }
            "AppExpr" => {
                let Some(se) = node.child_rule("SimpleExpr") else {
                    return bind_all(node, env);
                };
                let args: Vec<&CstNode> = node
                    .child_rules("ArgExpr")
                    .into_iter()
                    .filter_map(|a| a.child_rule("SimpleExpr"))
                    .collect();
                if args.is_empty() {
                    return self.tc_pat(tc, se, expected, env);
                }
                let Some(cty) = self.pat_ctor_type(tc, se) else {
                    return bind_all(node, env);
                };
                let mut cur = cty;
                for a in args {
                    let (d, c) = tc.split_arrow(&cur);
                    self.tc_pat(tc, a, &d, env);
                    cur = c;
                }
                if unify(&mut tc.s, expected, &cur).is_err() {
                    tc.gadt_refined = true;
                }
            }
            "SimplerExpr" => {
                if let Some(a) = node.child_rule("Atom") {
                    if let Some(c) = a.child_rule("Constant") {
                        let lt = constant_ty(tc, c);
                        if unify(&mut tc.s, expected, &lt).is_err() {
                            tc.gadt_refined = true;
                        }
                        return;
                    }
                    if let Some(nm) = a.child_rule("Name") {
                        let raw = clean_idr_name(nm);
                        let is_ctor = split_qualified(&raw).is_some()
                            || raw.starts_with(|c: char| c.is_ascii_uppercase())
                            || self.pat_ctor_type(tc, node).is_some();
                        if is_ctor {
                            if let Some(cty) = self.pat_ctor_type(tc, node)
                                && unify(&mut tc.s, expected, &cty).is_err()
                            {
                                tc.gadt_refined = true;
                            }
                        } else {
                            env.insert(raw, Local::Mono(expected.clone()));
                        }
                        return;
                    }
                    return;
                }
                if let Some(be) = node.child_rule("BracketedExpr") {
                    let mut items: Vec<&CstNode> = be.child_rules("TypeExpr");
                    if let Some(net) = be
                        .child_rule("Tuple")
                        .and_then(|t| t.child_rule("NonEmptyTuple"))
                        .or_else(|| be.child_rule("NonEmptyTuple"))
                    {
                        items.extend(net.child_rules("TypeExpr"));
                    }
                    if items.len() == 1 {
                        return self.tc_pat(tc, items[0], expected, env);
                    }
                    let tys: Vec<Ty> = items.iter().map(|_| tc.fresh()).collect();
                    if unify(&mut tc.s, expected, &tuple_ty(tys.clone())).is_err() {
                        tc.gadt_refined = true;
                    }
                    for (i, t) in items.iter().zip(tys) {
                        self.tc_pat(tc, i, &t, env);
                    }
                    return;
                }
                if let Some(le) = node.child_rule("ListExpr") {
                    let elem = tc.fresh();
                    let lst = tc.listy(elem.clone());
                    if unify(&mut tc.s, expected, &lst).is_err() {
                        tc.gadt_refined = true;
                    }
                    for e in le.child_rules("Expr") {
                        self.tc_pat(tc, e, &elem, env);
                    }
                    return;
                }
                bind_all(node, env);
            }
            _ => bind_all(node, env),
        }
    }

    /// The instantiated type of the constructor a pattern head names, if known.
    fn pat_ctor_type(&mut self, tc: &mut Tc, se: &CstNode) -> Option<Ty> {
        let nm = se.find_first("Name")?;
        let raw = clean_idr_name(nm);
        let r = self.resolve_pat_ctor(nm, &raw).ok()??;
        let f =
            tc.t.ctor_types
                .get(&r.0)
                .cloned()
                .or_else(|| builtin_ctor_type(&r.0))?;
        Some(self.inst_listy(tc, &r.0, &f))
    }

    /// Instantiate a constructor type; `Nil`/`Cons` get a defaulting container.
    fn inst_listy(&mut self, tc: &mut Tc, sym: &str, f: &FnType) -> Ty {
        match sym {
            "Nil" => {
                let e = tc.fresh();
                tc.listy(e)
            }
            "Cons" => {
                let e = tc.fresh();
                let l = tc.listy(e.clone());
                Ty::arrows(vec![e, l.clone()], l)
            }
            _ => tc.instantiate(f).0,
        }
    }

    // ----- expressions -----

    fn tc_check(
        &mut self,
        tc: &mut Tc,
        node: &CstNode,
        expected: &Ty,
        env: &Env,
    ) -> Result<(), String> {
        let actual = self.tc_infer(tc, node, env)?;
        tc.check_ty_at(node, expected, &actual)
    }

    fn tc_infer(&mut self, tc: &mut Tc, node: &CstNode, env: &Env) -> Result<Ty, String> {
        match node.kind.as_str() {
            "TypeExpr" => {
                if let Some(e) = node.child_rule("Expr") {
                    if node.child_rule("BindSymbol").is_some() {
                        // A type in expression position (`the (List Int) ...` is handled by
                        // the caller); a function type is a value of `Type`.
                        return Ok(Ty::Undetermined);
                    }
                    return self.tc_infer(tc, e, env);
                }
                if let Some(b) = node.child_rule("Binder")
                    && let Some(lam) = b.child_rule("Lam")
                {
                    return self.tc_lam(tc, lam, env);
                }
                Ok(Ty::Undetermined)
            }
            "Expr" => {
                if let Some(l) = node.child_rule("Let") {
                    return self.tc_let(tc, l, env);
                }
                match node.child_rule("OpExpr") {
                    Some(oe) => self.tc_infer(tc, oe, env),
                    None => Ok(Ty::Undetermined),
                }
            }
            "OpExpr" => match node.child_rule("OpExprBase") {
                Some(b) => self.tc_op_chain(tc, b, env),
                None => Ok(Ty::Undetermined),
            },
            "AppExpr" => self.tc_app_expr(tc, node, env),
            "ArgExpr" => match node.child_rule("SimpleExpr") {
                Some(se) => self.tc_infer(tc, se, env),
                None => Ok(Ty::Undetermined),
            },
            "SimpleExpr" => self.tc_simple_expr(tc, node, env),
            _ => Ok(Ty::Undetermined),
        }
    }

    fn tc_let(&mut self, tc: &mut Tc, l: &CstNode, env: &Env) -> Result<Ty, String> {
        let mut env = env.clone();
        if let Some(nb) = l.child_rule("NonEmptyBlock") {
            env = self.tc_let_blocks(tc, &nb.find_all("LetBlock"), &env)?;
        }
        match l.child_rule("TypeExpr") {
            Some(te) => self.tc_infer(tc, te, &env),
            None => Ok(Ty::Undetermined),
        }
    }

    fn tc_let_blocks(&mut self, tc: &mut Tc, lbs: &[&CstNode], env: &Env) -> Result<Env, String> {
        let mut env = env.clone();
        let t = tc.t.clone();
        let mut claims: BTreeMap<String, FnType> = BTreeMap::new();
        for lb in lbs {
            if let Some(td) = lb.child_rule("TopDecl")
                && let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let f = self.read_fn_type(tyd.child_rule("TypeExpr"), &t);
                for nm in tyd.child_rules("Name") {
                    claims.insert(clean_idr_name(nm), f.clone());
                }
            }
        }
        for lb in lbs {
            if let Some(binder) = lb.child_rule("LetBinder") {
                let Some(lhs) = binder.child_rule("Expr") else {
                    continue;
                };
                let tes = binder.child_rules("TypeExpr");
                let Some(rhs) = tes.last() else {
                    continue;
                };
                if let Some((head, _)) = super::extract_let_fn_head(lhs) {
                    // `let f x = e`: a local function, typed by its claim if any.
                    let local = match claims.get(&head) {
                        Some(f) => Local::Poly(f.clone()),
                        None => Local::Mono(Ty::Undetermined),
                    };
                    let mut inner = env.clone();
                    inner.insert(head.clone(), local.clone());
                    let mut cur = claims.get(&head).map_or(Ty::Undetermined, |f| f.ty.clone());
                    if let Some(ae) = lhs
                        .child_rule("OpExpr")
                        .and_then(|o| o.child_rule("OpExprBase"))
                        .and_then(|o| o.child_rule("AppExpr"))
                    {
                        for a in ae.child_rules("ArgExpr") {
                            let (d, c) = match cur.clone() {
                                Ty::Pi {
                                    implicit: false,
                                    dom,
                                    cod,
                                    name: None,
                                    ..
                                } => (*dom, *cod),
                                _ => (Ty::Undetermined, Ty::Undetermined),
                            };
                            if let Some(se) = a.child_rule("SimpleExpr") {
                                self.tc_pat(tc, se, &d, &mut inner);
                            }
                            cur = c;
                        }
                    }
                    self.tc_check(tc, rhs, &cur, &inner)?;
                    env.insert(head, local);
                    continue;
                }
                let rty = self.tc_infer(tc, rhs, &env)?;
                if tes.len() > 1 {
                    let ann = self.read_ty(tes[0], &t);
                    tc.unify_at(rhs, &ann, &rty)?;
                }
                self.tc_pat(tc, lhs, &rty, &mut env);
            } else if lb.child_rule("TopDecl").is_some() {
                env = self.tc_local_block(tc, lb, &env)?;
            }
        }
        Ok(env)
    }

    fn tc_lam(&mut self, tc: &mut Tc, lam: &CstNode, env: &Env) -> Result<Ty, String> {
        if let Some(nb) = lam.child_rule("NonEmptyBlock") {
            let arg = tc.fresh();
            let res = tc.fresh();
            self.tc_case_alts(tc, &nb.find_all("CaseAlt"), &arg, &res, env)?;
            return Ok(Ty::arrow(arg, res));
        }
        let (Some(bl), Some(te)) = (lam.child_rule("BindList"), lam.child_rule("TypeExpr")) else {
            return Ok(Ty::Undetermined);
        };
        let mut env = env.clone();
        let mut params = Vec::new();
        for bi in bl.child_rules("BindItem") {
            let p = tc.fresh();
            if let Some(se) = bi.child_rule("SimpleExpr") {
                self.tc_pat(tc, se, &p, &mut env);
            }
            params.push(p);
        }
        let body = self.tc_infer(tc, te, &env)?;
        Ok(Ty::arrows(params, body))
    }

    fn tc_case_alts(
        &mut self,
        tc: &mut Tc,
        alts: &[&CstNode],
        scrut: &Ty,
        result: &Ty,
        env: &Env,
    ) -> Result<(), String> {
        for alt in alts {
            let prev_gadt = tc.gadt_refined;
            let mut env2 = env.clone();
            if let Some(p) = alt.child_rule("OpExpr") {
                self.tc_pat(tc, p, scrut, &mut env2);
            }
            let res = if let Some(te) = alt
                .child_rule("CaseRHS")
                .and_then(|r| r.child_rule("TypeExpr"))
            {
                self.tc_check(tc, te, result, &env2)
            } else {
                Ok(())
            };
            tc.gadt_refined = prev_gadt;
            res?;
        }
        Ok(())
    }

    /// An operator chain, folded with the lowering's precedences.
    fn tc_op_chain(&mut self, tc: &mut Tc, oeb: &CstNode, env: &Env) -> Result<Ty, String> {
        let mut atoms: Vec<(Ty, &CstNode)> = Vec::new();
        let mut ops: Vec<String> = Vec::new();
        self.tc_collect_ops(tc, oeb, &mut atoms, &mut ops, env)?;
        if ops.is_empty() {
            return Ok(atoms.pop().map_or(Ty::Undetermined, |(t, _)| t));
        }
        let first = atoms.remove(0);
        let pairs: Vec<(String, (Ty, &CstNode))> = ops.into_iter().zip(atoms).collect();
        let mut p = 0;
        let mut err: Option<String> = None;
        let (ty, _) = mimoid_lang_common::ast_kit::fold_infix(
            first,
            &pairs,
            1,
            &mut p,
            &|op| match op {
                "$" => (1, true),
                "<|>" => (2, false),
                "||" => (3, false),
                "&&" => (4, false),
                "==" | "/=" | "<" | "<=" | ">" | ">=" => (5, false),
                "::" => (6, true),
                "+" | "-" | "++" => (7, false),
                "*" | "/" | "mod" | "`mod`" => (8, false),
                _ => (6, false),
            },
            &mut |(l, ln), op, (r, rn)| {
                if err.is_some() {
                    return (Ty::Undetermined, ln);
                }
                match op_ty(tc, op, &l, &r, rn) {
                    Ok(t) => (t, ln),
                    Err(e) => {
                        err = Some(e);
                        (Ty::Undetermined, ln)
                    }
                }
            },
        );
        match err {
            Some(e) => Err(e),
            None => Ok(ty),
        }
    }

    fn tc_collect_ops<'n>(
        &mut self,
        tc: &mut Tc,
        oeb: &'n CstNode,
        atoms: &mut Vec<(Ty, &'n CstNode)>,
        ops: &mut Vec<String>,
        env: &Env,
    ) -> Result<(), String> {
        let Some(ae) = oeb.child_rule("AppExpr") else {
            return Ok(());
        };
        atoms.push((self.tc_app_expr(tc, ae, env)?, ae));
        if let Some(tail) = oeb.child_rule("OpTail") {
            if let Some(next) = tail.child_rule("OpExprBase") {
                ops.push("=".to_owned());
                self.tc_collect_ops(tc, next, atoms, ops, env)?;
            } else if let Some(te) = tail.child_rule("TypeExpr") {
                ops.push("$".to_owned());
                atoms.push((self.tc_infer(tc, te, env)?, te));
            } else if let Some(iop) = tail.child_rule("IOperator")
                && let Some(e) = tail.child_rule("Expr")
            {
                let mut op = iop.collect_text().trim().to_owned();
                if let Some(inner) = op.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
                    op = inner.to_owned();
                }
                ops.push(op);
                if let Some(inner) = e
                    .child_rule("OpExpr")
                    .and_then(|o| o.child_rule("OpExprBase"))
                {
                    self.tc_collect_ops(tc, inner, atoms, ops, env)?;
                } else {
                    atoms.push((self.tc_infer(tc, e, env)?, e));
                }
            }
        }
        Ok(())
    }

    fn tc_app_expr(&mut self, tc: &mut Tc, ae: &CstNode, env: &Env) -> Result<Ty, String> {
        if let Some(c) = ae.child_rule("Case") {
            let scrut = match c.child_rule("Expr") {
                Some(e) => {
                    let t = self.tc_infer(tc, e, env)?;
                    tc.skip_implicits(t)
                }
                None => Ty::Undetermined,
            };
            let res = tc.fresh();
            if let Some(b) = c.child_rule("Block") {
                self.tc_case_alts(tc, &b.find_all("CaseAlt"), &scrut, &res, env)?;
            }
            return Ok(res);
        }
        if let Some(db) = ae.child_rule("DoBlock") {
            if let Some(b) = db.child_rule("Block") {
                self.tc_do(tc, &b.find_all("DoAct"), env)?;
            }
            return Ok(Ty::Undetermined);
        }
        if let Some(lam) = ae.child_rule("Lam") {
            return self.tc_lam(tc, lam, env);
        }
        if let Some(ife) = ae.child_rule("If") {
            if let Some(c) = ife.child_rule("Expr") {
                self.tc_check(tc, c, &bool_ty(), env)?;
            }
            let res = tc.fresh();
            for te in ife.child_rules("TypeExpr") {
                self.tc_check(tc, te, &res, env)?;
            }
            return Ok(res);
        }
        if ae.child_rule("IOperator").is_some()
            && let Some(e) = ae.child_rule("Expr")
        {
            return self.tc_infer(tc, e, env);
        }
        let Some(se) = ae.child_rule("SimpleExpr") else {
            return Ok(Ty::Undetermined);
        };
        let args: Vec<&CstNode> = ae.child_rules("ArgExpr");
        if args.is_empty() {
            return self.tc_simple_expr(tc, se, env);
        }
        // `{ f := v } r`: a record update applied to its record.
        if let Some(rec) = se
            .child_rule("SimplerExpr")
            .and_then(|s| s.child_rule("Record"))
            .filter(|_| se.child_rule("PostfixProj").is_none())
        {
            let mut vals: Vec<&CstNode> = Vec::new();
            for a in &args {
                if a.child_rule("SimpleExpr").is_some() {
                    vals.push(a);
                }
            }
            let Some((first, rest)) = vals.split_first() else {
                return Ok(Ty::Undetermined);
            };
            let rty = self.tc_infer(tc, first, env)?;
            let res = self.tc_update(tc, rec, rty, env)?;
            return self.tc_apply_rest(tc, res, rest, env);
        }
        let named: Vec<Option<String>> = args
            .iter()
            .filter_map(|a| a.child_rule("BraceArgs"))
            .filter(|b| b.collect_text().trim_start().starts_with("@{"))
            .map(|b| {
                Some(
                    b.collect_text()
                        .trim()
                        .trim_start_matches("@{")
                        .trim_end_matches('}')
                        .trim()
                        .to_owned(),
                )
            })
            .collect();
        let vals: Vec<&CstNode> = args
            .iter()
            .copied()
            .filter(|a| a.child_rule("SimpleExpr").is_some())
            .collect();
        if let Some(nm) = simple_name(se) {
            let raw = clean_idr_name(nm);
            if !env.contains_key(&raw) {
                if raw == "the"
                    && vals.len() >= 2
                    && matches!(
                        self.resolve(nm, &raw, &BTreeMap::new()),
                        Ok(Resolved::Builtin(_))
                    )
                {
                    let t = tc.t.clone();
                    let ty = self.read_ty(vals[0], &t);
                    self.tc_check(tc, vals[1], &ty, env)?;
                    return self.tc_apply_rest(tc, ty, &vals[2..], env);
                }
                if let Some(rec_field) = self.field_head(tc, nm, &raw) {
                    let (rec, field) = rec_field;
                    let Some((first, rest)) = vals.split_first() else {
                        return Ok(Ty::Undetermined);
                    };
                    let aty = self.tc_infer(tc, first, env)?;
                    let fty = match rec {
                        Some(r) => {
                            tc.decided
                                .push((key(nm), Decision::Field { record: r.clone() }));
                            self.instantiate_field(tc, &r, &field, &aty)
                        }
                        None => self.tc_field(tc, nm, &field, aty),
                    };
                    return self.tc_apply_rest(tc, fty, rest, env);
                }
            }
            let hty = self.tc_name(tc, nm, &raw, env, named)?;
            return self.tc_apply_rest(tc, hty, &vals, env);
        }
        let hty = self.tc_simple_expr(tc, se, env)?;
        self.tc_apply_rest(tc, hty, &vals, env)
    }

    fn tc_apply_rest(
        &mut self,
        tc: &mut Tc,
        mut fty: Ty,
        args: &[&CstNode],
        env: &Env,
    ) -> Result<Ty, String> {
        for a in args {
            let (d, c) = tc.split_arrow(&fty);
            let aty = self.tc_infer(tc, a, env)?;
            tc.check_ty_at(a, &d, &aty)?;
            fty = c;
        }
        Ok(fty)
    }

    /// A record update `{ f := v, g $= h }` applied to a value of type `rty`.
    fn tc_update(&mut self, tc: &mut Tc, rec: &CstNode, rty: Ty, env: &Env) -> Result<Ty, String> {
        let fus = rec.child_rules("FieldUpdate");
        let mut fields = Vec::new();
        for fu in &fus {
            if fu.child_rule("PostfixProj").is_some() || fu.has_token("->") {
                return Err(format!(
                    "{}:{}: unsupported nested record update",
                    fu.span.start.line, fu.span.start.column
                ));
            }
            if let Some(n) = fu.child_rule("Name") {
                fields.push(clean_idr_name(n));
            }
        }
        let p = Pending::Update {
            key: key(rec),
            pos: pos(rec),
            fields: fields.clone(),
            arg: rty.clone(),
        };
        let record = if self.try_settle_record(tc, &p, false)? {
            tc.decided.iter().rev().find_map(|(k, x)| match x {
                Decision::Update { record } if *k == key(rec) => Some(record.clone()),
                _ => None,
            })
        } else {
            tc.pending.push(p);
            None
        };
        for (fu, f) in fus.iter().zip(&fields) {
            let fty = match &record {
                Some(r) => self.instantiate_field(tc, r, f, &rty),
                None => Ty::Undetermined,
            };
            let Some(te) = fu.child_rule("TypeExpr") else {
                continue;
            };
            if fu.has_token("$=") {
                self.tc_check(tc, te, &Ty::arrow(fty.clone(), fty), env)?;
            } else {
                self.tc_check(tc, te, &fty, env)?;
            }
        }
        Ok(rty)
    }

    fn tc_do(&mut self, tc: &mut Tc, acts: &[&CstNode], env: &Env) -> Result<(), String> {
        let mut env = env.clone();
        for act in acts {
            if let Some(nb) = act.child_rule("NonEmptyBlock") {
                env = self.tc_let_blocks(tc, &nb.find_all("LetBlock"), &env)?;
                continue;
            }
            if act.has_token("<-") {
                let rhs = act.child_rules("Expr");
                let Some(rhs_e) = rhs.last() else {
                    continue;
                };
                let rty = self.tc_infer(tc, rhs_e, &env)?;
                let elem = match tc.s.apply(&rty) {
                    Ty::App(_, a) => *a,
                    _ => Ty::Undetermined,
                };
                if let Some(dbn) = act.child_rule("DoBindName") {
                    let n = dbn.collect_text().trim().to_owned();
                    if n != "_" {
                        env.insert(n, Local::Mono(elem));
                    }
                } else if rhs.len() > 1 {
                    self.tc_pat(tc, rhs[0], &elem, &mut env);
                }
                continue;
            }
            if let Some(e) = act.child_rule("Expr") {
                self.tc_infer(tc, e, &env)?;
            }
        }
        Ok(())
    }

    /// `e`, `e.f.g`.
    fn tc_simple_expr(&mut self, tc: &mut Tc, se: &CstNode, env: &Env) -> Result<Ty, String> {
        let mut ty = match se.child_rule("SimplerExpr") {
            Some(s) => self.tc_simpler(tc, s, env)?,
            None => Ty::Undetermined,
        };
        for pp in se.child_rules("PostfixProj") {
            let f = pp.collect_text().trim().trim_start_matches('.').to_owned();
            ty = self.tc_field(tc, pp, &f, ty);
        }
        Ok(ty)
    }

    fn tc_simpler(&mut self, tc: &mut Tc, sre: &CstNode, env: &Env) -> Result<Ty, String> {
        if sre.child_rule("StrLit").is_some() {
            return Ok(string());
        }
        if let Some(lam) = sre.child_rule("Lam") {
            return self.tc_lam(tc, lam, env);
        }
        if let Some(rec) = sre.child_rule("Record") {
            let r = tc.fresh();
            let res = self.tc_update(tc, rec, r.clone(), env)?;
            return Ok(Ty::arrow(r, res));
        }
        if let Some(be) = sre.child_rule("BracketedExpr") {
            if let Some(e) = be.child_rule("Expr") {
                // An operator section: type the operand only.
                self.tc_infer(tc, e, env)?;
                return Ok(Ty::Undetermined);
            }
            let mut items: Vec<&CstNode> = be.child_rules("TypeExpr");
            if let Some(net) = be
                .child_rule("Tuple")
                .and_then(|t| t.child_rule("NonEmptyTuple"))
                .or_else(|| be.child_rule("NonEmptyTuple"))
            {
                items.extend(net.child_rules("TypeExpr"));
            }
            if be.child_rule("IOperator").is_some() || be.has_token("**") {
                for i in &items {
                    self.tc_infer(tc, i, env)?;
                }
                return Ok(Ty::Undetermined);
            }
            let mut tys = Vec::new();
            for i in &items {
                tys.push(self.tc_infer(tc, i, env)?);
            }
            return Ok(tuple_ty(tys));
        }
        if let Some(le) = sre.child_rule("ListExpr") {
            let elem = tc.fresh();
            for e in le.child_rules("Expr") {
                self.tc_check(tc, e, &elem, env)?;
            }
            return Ok(tc.listy(elem));
        }
        if let Some(a) = sre.child_rule("Atom") {
            if let Some(c) = a.child_rule("Constant") {
                return Ok(constant_ty(tc, c));
            }
            if let Some(nm) = a.child_rule("Name") {
                let raw = clean_idr_name(nm);
                let txt = nm.collect_text();
                if let Some(fs) = section_fields(&txt) {
                    // `(.f)`: a projection function.
                    let arg = tc.fresh();
                    let mut cur = arg.clone();
                    if fs.len() == 1 {
                        cur = self.tc_field(tc, nm, &fs[0], cur);
                    } else {
                        cur = Ty::Undetermined;
                    }
                    return Ok(Ty::arrow(arg, cur));
                }
                if !env.contains_key(&raw)
                    && let Some((rec, field)) = self.field_head(tc, nm, &raw)
                {
                    let arg = tc.fresh();
                    let res = match rec {
                        Some(r) => {
                            tc.decided
                                .push((key(nm), Decision::Field { record: r.clone() }));
                            self.instantiate_field(tc, &r, &field, &arg)
                        }
                        None => self.tc_field(tc, nm, &field, arg.clone()),
                    };
                    return Ok(Ty::arrow(arg, res));
                }
                return self.tc_name(tc, nm, &raw, env, Vec::new());
            }
        }
        Ok(Ty::Undetermined)
    }

    /// A name that is a record field: `f` (record chosen by type, `None`) or `R.f`.
    fn field_head(
        &mut self,
        tc: &Tc,
        _nm: &CstNode,
        raw: &str,
    ) -> Option<(Option<String>, String)> {
        if let Some((q, f)) = split_qualified(raw) {
            let t = tc.t.clone();
            let rec = self.lookup_type(q, &t)?;
            let r = t.records.get(&rec)?;
            r.field_index(f)?;
            return Some((Some(rec), f.to_owned()));
        }
        let cands = tc.t.fields.get(raw)?;
        if cands.is_empty() {
            return None;
        }
        // A top-level function of this file with the same name wins.
        if self
            .file_modules
            .iter()
            .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
        {
            return None;
        }
        Some((None, raw.to_owned()))
    }

    /// The type of a name in an expression; records pending method and constraint
    /// decisions.
    fn tc_name(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        raw: &str,
        env: &Env,
        named: Vec<Option<String>>,
    ) -> Result<Ty, String> {
        if let Some(l) = env.get(raw) {
            return Ok(match l.clone() {
                Local::Mono(t) => t,
                Local::Poly(f) => tc.instantiate(&f).0,
            });
        }
        if split_qualified(raw).is_none()
            && let Some(ms) = tc.t.methods.get(raw).cloned()
            && let Some((iface, index)) = ms.first().cloned()
            && !self
                .file_modules
                .iter()
                .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
        {
            let Some(info) = tc.t.ifaces.get(&iface).cloned() else {
                return Ok(Ty::Undetermined);
            };
            let map: BTreeMap<String, Ty> = info
                .iface
                .params
                .iter()
                .map(|p| (p.clone(), tc.fresh()))
                .collect();
            let args: Vec<Ty> = info.iface.params.iter().map(|p| map[p].clone()).collect();
            let mty = info.iface.methods[index].1.subst_vars(&map);
            let (ty, _) = tc.instantiate(&FnType::plain(mty));
            tc.pending.push(Pending::Method {
                key: key(nm),
                pos: pos(nm),
                name: raw.to_owned(),
                iface,
                index,
                args,
                named: named.into_iter().next().flatten(),
            });
            return Ok(ty);
        }
        let Ok(r) = self.resolve(nm, raw, &BTreeMap::new()) else {
            return Ok(Ty::Undetermined);
        };
        Ok(match r {
            Resolved::Fn { sym, .. } => match tc.t.fn_types.get(&sym).cloned() {
                Some(f) => {
                    // Inside a `parameters` block, the block parameters are already passed
                    // and stay the caller's (ADR 0062).
                    let k = self.shared_params(&sym).len();
                    let (f, keep) = drop_explicit(&f, k);
                    let (ty, cs) = tc.instantiate_keeping(&f, &keep);
                    if !cs.is_empty() {
                        tc.pending.push(Pending::Call {
                            key: key(nm),
                            pos: pos(nm),
                            name: raw.to_owned(),
                            constraints: cs,
                            named,
                        });
                    }
                    ty
                }
                None => Ty::Undetermined,
            },
            Resolved::Ctor { sym, .. } => {
                match tc
                    .t
                    .ctor_types
                    .get(&sym)
                    .cloned()
                    .or_else(|| builtin_ctor_type(&sym))
                {
                    Some(f) => self.inst_listy(tc, &sym, &f),
                    None => Ty::Undetermined,
                }
            }
            Resolved::Builtin(b) => builtin_ty(tc, &b),
            Resolved::Local(_) => Ty::Undetermined,
        })
    }
}

/// The declared type of a definition in `parameters` blocks without the binders of the
/// block parameters `params`, which are bound in the returned environment instead.
fn block_scope(ty: Option<Ty>, params: &[String]) -> (Option<Ty>, Env) {
    let mut env = Env::new();
    let Some(mut cur) = ty else {
        for p in params {
            env.insert(p.clone(), Local::Mono(Ty::Undetermined));
        }
        return (None, env);
    };
    let mut left = params.len();
    while left > 0 {
        let Ty::Pi {
            name,
            implicit,
            dom,
            cod,
            ..
        } = cur
        else {
            break;
        };
        if !implicit {
            if let Some(n) = name {
                env.insert(n, Local::Mono(*dom));
            }
            left -= 1;
        }
        cur = *cod;
    }
    (Some(cur), env)
}

/// Bind every lowercase name in a pattern that the checker does not model.
fn bind_all(node: &CstNode, env: &mut Env) {
    for nm in node.find_all("Name") {
        let raw = clean_idr_name(nm);
        if raw.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !raw.contains('.') {
            env.insert(raw, Local::Mono(Ty::Undetermined));
        }
    }
    if node.kind == "Name" {
        let raw = clean_idr_name(node);
        env.insert(raw, Local::Mono(Ty::Undetermined));
    }
}

fn constant_ty(tc: &mut Tc, c: &CstNode) -> Ty {
    if c.child_rule("PrimType").is_some() {
        return Ty::con("Type");
    }
    let txt = c.collect_text();
    let txt = txt.trim();
    if txt.starts_with('\'') {
        return Ty::con("Char");
    }
    if txt.contains('.') && txt.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        return Ty::con("Double");
    }
    if txt.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        return tc.lit();
    }
    Ty::Undetermined
}

fn op_ty(tc: &mut Tc, op: &str, l: &Ty, r: &Ty, rn: &CstNode) -> Result<Ty, String> {
    match op {
        "+" | "-" | "*" | "/" | "mod" | "div" | "++" => {
            tc.unify_at(rn, l, r)?;
            Ok(l.clone())
        }
        "==" | "/=" | "<" | "<=" | ">" | ">=" => {
            tc.unify_at(rn, l, r)?;
            Ok(bool_ty())
        }
        "&&" | "||" => {
            tc.unify_at(rn, &bool_ty(), l)?;
            tc.unify_at(rn, &bool_ty(), r)?;
            Ok(bool_ty())
        }
        "::" => {
            let lst = tc.listy(l.clone());
            tc.unify_at(rn, &lst, r)?;
            Ok(lst)
        }
        "$" => {
            let (d, c) = tc.split_arrow(l);
            tc.unify_at(rn, &d, r)?;
            Ok(c)
        }
        _ => Ok(Ty::Undetermined),
    }
}

fn builtin_ctor_type(sym: &str) -> Option<FnType> {
    let a = || Ty::var("a");
    let b = || Ty::var("b");
    let ty = match sym {
        "Nil" | "Cons" => Ty::Undetermined,
        "Just" => Ty::arrow(a(), Ty::app(Ty::con("Maybe"), a())),
        "Nothing" => Ty::app(Ty::con("Maybe"), a()),
        "Left" => Ty::arrow(a(), Ty::apps(Ty::con("Either"), vec![a(), b()])),
        "Right" => Ty::arrow(b(), Ty::apps(Ty::con("Either"), vec![a(), b()])),
        "True" | "False" => bool_ty(),
        _ => return None,
    };
    Some(FnType::plain(ty))
}

fn builtin_ty(tc: &mut Tc, b: &str) -> Ty {
    let a = tc.fresh();
    match b {
        "show" => Ty::arrow(a, string()),
        "putStrLn" | "putStr" => Ty::arrow(string(), io(Ty::con("Unit"))),
        "printLn" | "print" => Ty::arrow(a, io(Ty::con("Unit"))),
        "pure" => {
            let f = tc.fresh();
            Ty::arrow(a.clone(), Ty::app(f, a))
        }
        "not" => Ty::arrow(bool_ty(), bool_ty()),
        "map" => {
            let b2 = tc.fresh();
            let f = tc.fresh();
            Ty::arrows(
                vec![Ty::arrow(a.clone(), b2.clone()), Ty::app(f.clone(), a)],
                Ty::app(f, b2),
            )
        }
        _ => Ty::Undetermined,
    }
}

/// The record among the candidates for `fields` that `arg` has, or the only candidate.
fn choose_record(tc: &Tc, arg: &Ty, fields: &[String]) -> Option<String> {
    let has_all = |r: &str| {
        tc.t.records
            .get(r)
            .is_some_and(|ri| fields.iter().all(|f| ri.field_index(f).is_some()))
    };
    if let Some(h) = tc.s.apply(arg).head_con()
        && has_all(h)
    {
        return Some(h.to_owned());
    }
    let cands: Vec<&String> =
        tc.t.fields
            .get(fields.first()?)?
            .iter()
            .filter(|r| has_all(r))
            .collect();
    match (cands.as_slice(), tc.s.apply(arg)) {
        ([only], t) if !matches!(t.head_con(), Some(h) if tc.t.records.contains_key(h) && h != *only) => {
            Some((*only).clone())
        }
        _ => None,
    }
}

fn is_type_op(name: &str) -> bool {
    !matches!(name, "=" | "===" | "~=~")
        && name
            .chars()
            .any(|c| !c.is_ascii_alphanumeric() && c != '.' && c != '_' && c != '-')
}

fn has_unevaluated_type(ty: &Ty) -> bool {
    match ty {
        Ty::Con(c) => c.starts_with("%fn:") || is_type_op(c),
        Ty::App(f, a) => {
            matches!(f.spine().0, Ty::Var(_))
                || has_unevaluated_type(f)
                || has_unevaluated_type(a)
        }
        Ty::Pi { dom, cod, .. } => has_unevaluated_type(dom) || has_unevaluated_type(cod),
        _ => false,
    }
}

fn has_var(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) => true,
        Ty::App(f, a) => has_var(f) || has_var(a),
        Ty::Pi { dom, cod, .. } => has_var(dom) || has_var(cod),
        _ => false,
    }
}
