//! Lowering of `record`s, `interface`s and implementations, and of the expressions whose
//! meaning the type checker decided (ADR 0057).

use super::check::{Decision, Prim, SuperDict, ValueArg};
use super::number;
use super::tables::{
    DataCtorInfo, DataInfo, IfaceInfo, Tables, has_record_body, iface_items, impl_defs,
    impl_header, impl_symbol, record_ctor_name, record_fields,
};
use super::{
    Binding, IoMode, LowerCtx, TAG_TUPLE2, TypedExpr, clean_idr_name, extract_clause_lhs,
    extract_clause_lhs_from_ca,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, case_expr, clean_sym, closure, if_else, let_in, make_con, prim,
    simple_fn, str_lit, unit, var,
};
use mimoid_lang_common::names::{ModulePath, symbol_part};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{
    Constraint, Dict, DictLayout, Subst, Ty, dict_field, lower_dict, resolve_in,
};
use std::collections::{BTreeMap, BTreeSet};

/// Whether `di` is the `()` of the prelude, whose value has no constructor.
fn is_unit(di: &DataInfo) -> bool {
    di.ctors.iter().any(|c| c.sym == "MkUnit")
}

fn layout(t: &Tables, iface: &str) -> Option<DictLayout> {
    t.ifaces.get(iface).map(|i| DictLayout {
        tag: i.tag,
        ctor: i.ctor_sym.clone(),
        arity: i.arity(),
    })
}

/// The number of explicit arguments of a type.
pub(super) fn explicit_arity(t: &Ty) -> usize {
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
        self.decisions.name(n).cloned()
    }

    pub(super) fn lower_dict_expr(&mut self, d: &Dict) -> FrontendExpr {
        self.ensure_builtin_dict(d);
        let t = self.tables.clone();
        lower_dict(d, &self.dict_params, &|i| layout(&t, i), &mut self.fresh)
    }

    fn ensure_builtin_dict(&mut self, d: &Dict) {
        match d {
            Dict::Param(_) => {}
            Dict::Super { of, .. } => self.ensure_builtin_dict(of),
            Dict::Instance { symbol, args } => {
                for a in args {
                    self.ensure_builtin_dict(a);
                }
                if symbol.starts_with("__bi_")
                    && self.rt_emitted.borrow_mut().insert(symbol.clone())
                {
                    self.emit_builtin_instance(symbol);
                }
            }
        }
    }

    fn ensure_builtin_default(&mut self, dsym: &str) {
        if !dsym.starts_with("__bd_") || !self.rt_emitted.borrow_mut().insert(dsym.to_owned()) {
            return;
        }
        let d = self.fresh.fresh("_dict");
        let x = self.fresh.fresh("_x");
        let y = self.fresh.fresh("_y");
        let t = self.tables.clone();
        let ordering_tags = |ctx: &mut Self| {
            (
                ctx.ctors.get_or_register("LT", 0),
                ctx.ctors.get_or_register("EQ", 0),
                ctx.ctors.get_or_register("GT", 0),
            )
        };
        let (params, body) = match dsym {
            "__bd_Eq_ne" => {
                let (eq, _) = self.method_value("Eq", 0, &Dict::Param(0)).unwrap();
                // Dict::Param(0) expects dict_params[0] = d
                let _ = eq;
                let l = layout(&t, "Eq").unwrap();
                let m = dict_field(var(&d), &l, 0, &mut self.fresh);
                let body = if_else(
                    call_closure(m, vec![var(&x), var(&y)]),
                    bool_lit(false),
                    bool_lit(true),
                );
                (vec![d, x, y], body)
            }
            "__bd_Eq_eq" => {
                let l = layout(&t, "Eq").unwrap();
                let m = dict_field(var(&d), &l, 1, &mut self.fresh);
                let body = if_else(
                    call_closure(m, vec![var(&x), var(&y)]),
                    bool_lit(false),
                    bool_lit(true),
                );
                (vec![d, x, y], body)
            }
            "__bd_Ord_lt" | "__bd_Ord_gt" | "__bd_Ord_le" | "__bd_Ord_ge" => {
                let (lt, eq, gt) = ordering_tags(self);
                let l = layout(&t, "Ord").unwrap();
                let cmp_idx = t.ifaces.get("Ord").map_or(1, |i| i.iface.supers.len());
                let cmp = dict_field(var(&d), &l, cmp_idx, &mut self.fresh);
                let cv = self.fresh.fresh("_cmp");
                let want = match dsym {
                    "__bd_Ord_lt" => vec![(lt, "LT", true), (eq, "EQ", false), (gt, "GT", false)],
                    "__bd_Ord_gt" => vec![(lt, "LT", false), (eq, "EQ", false), (gt, "GT", true)],
                    "__bd_Ord_le" => vec![(lt, "LT", true), (eq, "EQ", true), (gt, "GT", false)],
                    _ => vec![(lt, "LT", false), (eq, "EQ", true), (gt, "GT", true)],
                };
                let body = let_in(
                    &cv,
                    call_closure(cmp, vec![var(&x), var(&y)]),
                    case_expr(
                        var(&cv),
                        want.into_iter()
                            .map(|(tag, cname, b)| FrontendAlt {
                                tag,
                                ctor_name: cname.to_owned(),
                                bindings: Vec::new(),
                                body: bool_lit(b),
                            })
                            .collect(),
                        None,
                    ),
                );
                (vec![d, x, y], body)
            }
            "__bd_Ord_max" | "__bd_Ord_min" => {
                let (lt, eq, gt) = ordering_tags(self);
                let l = layout(&t, "Ord").unwrap();
                let cmp_idx = t.ifaces.get("Ord").map_or(1, |i| i.iface.supers.len());
                let cmp = dict_field(var(&d), &l, cmp_idx, &mut self.fresh);
                let cv = self.fresh.fresh("_cmp");
                let x_on_lt = dsym == "__bd_Ord_min";
                let alts = vec![
                    FrontendAlt {
                        tag: lt,
                        ctor_name: "LT".to_owned(),
                        bindings: Vec::new(),
                        body: var(if x_on_lt { &x } else { &y }),
                    },
                    FrontendAlt {
                        tag: eq,
                        ctor_name: "EQ".to_owned(),
                        bindings: Vec::new(),
                        body: var(&x),
                    },
                    FrontendAlt {
                        tag: gt,
                        ctor_name: "GT".to_owned(),
                        bindings: Vec::new(),
                        body: var(if x_on_lt { &y } else { &x }),
                    },
                ];
                let body = let_in(
                    &cv,
                    call_closure(cmp, vec![var(&x), var(&y)]),
                    case_expr(var(&cv), alts, None),
                );
                (vec![d, x, y], body)
            }
            "__bd_Show_showPrec" => {
                let p = self.fresh.fresh("_p");
                let l = layout(&t, "Show").unwrap();
                let sh = dict_field(var(&d), &l, 0, &mut self.fresh);
                (vec![d, p, x.clone()], call_closure(sh, vec![var(&x)]))
            }
            "__bd_Show_show" => {
                let l = layout(&t, "Show").unwrap();
                let sp = dict_field(var(&d), &l, 1, &mut self.fresh);
                let open_tag = self.ctors.get_or_register("Open", 0);
                (
                    vec![d, x.clone()],
                    call_closure(sp, vec![make_con(open_tag, "Open", Vec::new()), var(&x)]),
                )
            }
            "__bd_Fractional_recip" => {
                // `recip x` is `1 / x`.
                let fractional = layout(&t, "Fractional").unwrap();
                let num = layout(&t, "Num").unwrap();
                let up = dict_field(var(&d), &fractional, 0, &mut self.fresh);
                let from_integer = dict_field(up, &num, 2, &mut self.fresh);
                let div = dict_field(var(&d), &fractional, 1, &mut self.fresh);
                let one = call_closure(from_integer, vec![mimoid_lang_common::exact::lit(1)]);
                (vec![d, x.clone()], call_closure(div, vec![one, var(&x)]))
            }
            "__bd_Monad_join" => {
                let l = layout(&t, "Monad").unwrap();
                let bind = dict_field(var(&d), &l, 1, &mut self.fresh);
                let id_lam = self.lift_closure(vec![y.clone()], var(&y), &BTreeSet::new());
                (
                    vec![d, x.clone()],
                    call_closure(bind, vec![var(&x), id_lam]),
                )
            }
            "__bd_Monad_bind" => {
                // `x >>= f` is `join (map f x)`.
                let layouts = ["Monad", "Applicative", "Functor"].map(|i| layout(&t, i));
                let [Some(monad), Some(applicative), Some(functor)] = layouts else {
                    let message = "`>>=` by `join` needs the `Functor` of the prelude";
                    let stop = mimoid_lang_common::ir::unsupported(&mut self.fresh, message);
                    self.funcs.push(simple_fn(dsym, true, vec![d, x, y], stop));
                    return;
                };
                let up = dict_field(var(&d), &monad, 0, &mut self.fresh);
                let up = dict_field(up, &applicative, 0, &mut self.fresh);
                let map = dict_field(up, &functor, 0, &mut self.fresh);
                let join = dict_field(var(&d), &monad, 2, &mut self.fresh);
                let body = call_closure(join, vec![call_closure(map, vec![var(&y), var(&x)])]);
                (vec![d, x, y], body)
            }
            _ => {
                let message = format!("`{dsym}` has no implementation");
                let stop = mimoid_lang_common::ir::unsupported(&mut self.fresh, &message);
                (vec![d, x, y], stop)
            }
        };
        self.funcs.push(simple_fn(dsym, true, params, body));
    }

    fn emit_builtin_instance(&mut self, sym: &str) {
        let t = self.tables.clone();
        if sym == "__bi_FromString_String" {
            let Some(info) = t.ifaces.get("FromString").cloned() else {
                return;
            };
            let s = self.fresh.fresh("_s");
            let id_fn = self.lift_closure(vec![s.clone()], var(&s), &BTreeSet::new());
            self.funcs.push(simple_fn(
                sym,
                true,
                Vec::new(),
                make_con(info.tag, info.ctor_sym, vec![id_fn]),
            ));
            return;
        }
        if sym == "__bi_Semigroup_String" {
            let Some(info) = t.ifaces.get("Semigroup").cloned() else {
                return;
            };
            let [x, y] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
            let body = prim(PrimOp::Append, vec![var(&x), var(&y)]);
            let append_fn = self.lift_closure(vec![x, y], body, &BTreeSet::new());
            self.funcs.push(simple_fn(
                sym,
                true,
                Vec::new(),
                make_con(info.tag, info.ctor_sym, vec![append_fn]),
            ));
            return;
        }
        if let Some(ty_name) = sym.strip_prefix("__bi_Interpolation_") {
            let Some(info) = t.ifaces.get("Interpolation").cloned() else {
                return;
            };
            let x = self.fresh.fresh("_x");
            let text = match Prim::named(ty_name) {
                Some(Prim::String) => var(&x),
                ty => self.show_integer(ty, var(&x)),
            };
            let f = format!("{sym}__interpolate");
            self.funcs.push(simple_fn(&f, false, vec![x], text));
            let dict = make_con(info.tag, info.ctor_sym, vec![closure(f, Vec::new())]);
            self.funcs.push(simple_fn(sym, true, Vec::new(), dict));
            return;
        }
        if let Some(ty_name) = sym.strip_prefix("__bi_Range_") {
            return self.emit_builtin_range(ty_name, sym);
        }
        if let Some(ty_name) = sym.strip_prefix("__bi_Alternative_") {
            let Some(info) = t.ifaces.get("Alternative").cloned() else {
                return;
            };
            let x = self.fresh.fresh("_x");
            let some = self.builtin_pure(ty_name, unit()); // ADR 0307: `()`
            let none = if ty_name == "Maybe" { "Nothing" } else { "Nil" };
            let none = make_con(self.ctors.get_or_register(none, 0), none, Vec::new());
            let f = format!("{sym}__guard");
            let body = if_else(var(&x), some, none);
            self.funcs.push(simple_fn(&f, false, vec![x], body));
            let dict = make_con(info.tag, info.ctor_sym, vec![closure(f, Vec::new())]);
            self.funcs.push(simple_fn(sym, true, Vec::new(), dict));
            return;
        }
        for class in ["Functor", "Applicative", "Monad"] {
            if let Some(ty_name) = sym.strip_prefix(&format!("__bi_{class}_")) {
                return self.emit_builtin_monad(class, ty_name, sym);
            }
        }
        for class in number::CLASSES {
            if let Some(ty_name) = sym.strip_prefix(&format!("__bi_{class}_")) {
                return self.emit_builtin_number(class, ty_name, sym);
            }
        }
        if let Some(ty_name) = sym.strip_prefix("__bi_Eq_") {
            self.emit_builtin_eq_ord_show("Eq", ty_name, sym);
        } else if let Some(ty_name) = sym.strip_prefix("__bi_Ord_") {
            self.emit_builtin_eq_ord_show("Ord", ty_name, sym);
        } else if let Some(ty_name) = sym.strip_prefix("__bi_Show_") {
            self.emit_builtin_eq_ord_show("Show", ty_name, sym);
        }
    }

    /// `x >>= \v => body` of a built-in monad, where `body` sees the names in `scope`.
    fn builtin_bind(
        &mut self,
        ty_name: &str,
        x: &str,
        v: &str,
        body: FrontendExpr,
        scope: &[&str],
    ) -> FrontendExpr {
        let (empty, full) = match ty_name {
            "IO" => return let_in(v, var(x), body),
            "Maybe" => (("Nothing", Vec::new()), "Just"),
            "Either" => {
                let e = self.fresh.fresh("_e");
                (("Left", vec![e]), "Right")
            }
            _ => {
                let scope = scope.iter().map(|s| (*s).to_owned()).collect();
                let f = self.lift_closure(vec![v.to_owned()], body, &scope);
                return app(self.ensure_rt_list_bind(), vec![f, var(x)]);
            }
        };
        let (none, fields) = empty;
        let none_tag = self.ctors.get_or_register(none, fields.len());
        let full_tag = self.ctors.get_or_register(full, 1);
        case_expr(
            var(x),
            vec![
                FrontendAlt {
                    tag: none_tag,
                    ctor_name: none.to_owned(),
                    body: make_con(none_tag, none, fields.iter().map(var).collect()),
                    bindings: fields,
                },
                FrontendAlt {
                    tag: full_tag,
                    ctor_name: full.to_owned(),
                    bindings: vec![v.to_owned()],
                    body,
                },
            ],
            None,
        )
    }

    /// `pure e` of a built-in monad.
    fn builtin_pure(&mut self, ty_name: &str, e: FrontendExpr) -> FrontendExpr {
        let (ctor, fields) = match ty_name {
            "IO" => return e,
            "Maybe" => ("Just", vec![e]),
            "Either" => ("Right", vec![e]),
            _ => {
                let nil = self.ctors.get_or_register("Nil", 0);
                ("Cons", vec![e, make_con(nil, "Nil", Vec::new())])
            }
        };
        let tag = self.ctors.get_or_register(ctor, fields.len());
        make_con(tag, ctor, fields)
    }

    /// The `Functor`, `Applicative` or `Monad` of `IO`, `Maybe`, `Either e` or `List`.
    fn emit_builtin_monad(&mut self, class: &str, ty_name: &str, sym: &str) {
        let t = self.tables.clone();
        let Some(info) = t.ifaces.get(class).cloned() else {
            return;
        };
        let mut fields = Vec::new();
        for sup in &info.iface.supers {
            fields.push(self.lower_dict_expr(&Dict::Instance {
                symbol: format!("__bi_{}_{ty_name}", sup.iface),
                args: Vec::new(),
            }));
        }
        for (method, _) in &info.iface.methods {
            let [f, x, g, v] = ["_f", "_x", "_g", "_v"].map(|n| self.fresh.fresh(n));
            if ty_name == "IO" {
                let (params, inner, cap) = match method.as_str() {
                    "map" => (
                        vec![f.clone(), x.clone()],
                        let_in(
                            &v,
                            self.run_action(var(&x)),
                            call_closure(var(&f), vec![var(&v)]),
                        ),
                        BTreeSet::from([f, x]),
                    ),
                    "pure" => (vec![x.clone()], var(&x), BTreeSet::from([x])),
                    "<*>" => (
                        vec![f.clone(), x.clone()],
                        let_in(
                            &g,
                            self.run_action(var(&f)),
                            let_in(
                                &v,
                                self.run_action(var(&x)),
                                call_closure(var(&g), vec![var(&v)]),
                            ),
                        ),
                        BTreeSet::from([f, x]),
                    ),
                    ">>=" => (
                        vec![x.clone(), f.clone()],
                        let_in(
                            &v,
                            self.run_action(var(&x)),
                            self.run_action(call_closure(var(&f), vec![var(&v)])),
                        ),
                        BTreeSet::from([x, f]),
                    ),
                    _ => (
                        vec![x.clone()],
                        let_in(&v, self.run_action(var(&x)), self.run_action(var(&v))),
                        BTreeSet::from([x]),
                    ),
                };
                let io = self.fresh.fresh("_io");
                let action = self.lift_closure(vec![io], inner, &cap);
                fields.push(self.lift_closure(params, action, &BTreeSet::new()));
                continue;
            }
            let call = |f: &str| call_closure(var(f), vec![var(&v)]);
            let (params, body) = match method.as_str() {
                "map" => {
                    let e = self.builtin_pure(ty_name, call(&f));
                    let body = self.builtin_bind(ty_name, &x, &v, e, &[&f]);
                    (vec![f, x], body)
                }
                "pure" => {
                    let body = self.builtin_pure(ty_name, var(&x));
                    (vec![x], body)
                }
                "<*>" => {
                    let e = self.builtin_pure(ty_name, call(&g));
                    let inner = self.builtin_bind(ty_name, &x, &v, e, &[&g]);
                    let body = self.builtin_bind(ty_name, &f, &g, inner, &[&x]);
                    (vec![f, x], body)
                }
                ">>=" => {
                    let body = self.builtin_bind(ty_name, &x, &v, call(&f), &[&f]);
                    (vec![x, f], body)
                }
                _ => {
                    let body = self.builtin_bind(ty_name, &x, &v, var(&v), &[]);
                    (vec![x], body)
                }
            };
            fields.push(self.lift_closure(params, body, &BTreeSet::new()));
        }
        self.funcs.push(simple_fn(
            sym,
            true,
            Vec::new(),
            make_con(info.tag, info.ctor_sym, fields),
        ));
    }

    /// The function that joins the lists `f` gives for each element of a list.
    fn ensure_rt_list_bind(&mut self) -> String {
        let bind = self.gen_sym("_rt_list_bind");
        if self.rt_emitted.borrow_mut().insert(bind.clone()) {
            let onto = self.gen_sym("_rt_list_onto");
            let nil = self.ctors.get_or_register("Nil", 0);
            let cons = self.ctors.get_or_register("Cons", 2);
            let on_list = |list: &str, empty, body| {
                let alt = |tag, name: &str, bindings: &[&str], body| FrontendAlt {
                    tag,
                    ctor_name: name.to_owned(),
                    bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
                    body,
                };
                let alts = vec![
                    alt(nil, "Nil", &[], empty),
                    alt(cons, "Cons", &["_h", "_t"], body),
                ];
                case_expr(var(list), alts, None)
            };
            let first = call_closure(var("_f"), vec![var("_h")]);
            let body = on_list(
                "_xs",
                make_con(nil, "Nil", Vec::new()),
                app(&onto, vec![first, var("_f"), var("_t")]),
            );
            let params = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
            self.funcs
                .push(simple_fn(&bind, false, params(&["_f", "_xs"]), body));
            let more = app(&onto, vec![var("_t"), var("_f"), var("_xs")]);
            let body = on_list(
                "_ys",
                app(&bind, vec![var("_f"), var("_xs")]),
                make_con(cons, "Cons", vec![var("_h"), more]),
            );
            self.funcs
                .push(simple_fn(&onto, false, params(&["_ys", "_f", "_xs"]), body));
        }
        bind
    }

    fn emit_builtin_eq_ord_show(&mut self, iface: &str, ty_name: &str, sym: &str) {
        let t = self.tables.clone();
        let Some(info) = t.ifaces.get(iface).cloned() else {
            return;
        };
        let number = Prim::named(ty_name).filter(|p| *p != Prim::Nat || self.is_nat_ctor("S"));
        if ty_name != "Bool"
            && ty_name != "Fin"
            && number.is_none()
            && let Some(di) = t.data_defs.get(ty_name).cloned()
        {
            let ctx: Vec<Constraint> = di
                .params
                .iter()
                .map(|p| Constraint {
                    iface: iface.to_owned(),
                    args: vec![Ty::var(p)],
                })
                .collect();
            self.emit_derived_dict(sym, &di, &info, &ctx, iface);
            return;
        }
        let dicts: Vec<String> = Vec::new();
        let lt_tag = self.ctors.get_or_register("LT", 0);
        let eq_tag = self.ctors.get_or_register("EQ", 0);
        let gt_tag = self.ctors.get_or_register("GT", 0);
        match iface {
            "Eq" => {
                let x = self.fresh.fresh("_x");
                let y = self.fresh.fresh("_y");
                if ty_name == "String" {
                    let eq_fn = format!("{sym}__eq");
                    let ne_fn = format!("{sym}__ne");
                    let eq_b = prim(PrimOp::StrEq, vec![var(&x), var(&y)]);
                    let ne_b = if_else(
                        prim(PrimOp::StrEq, vec![var(&x), var(&y)]),
                        bool_lit(false),
                        bool_lit(true),
                    );
                    self.funcs
                        .push(simple_fn(&eq_fn, false, vec![x.clone(), y.clone()], eq_b));
                    self.funcs.push(simple_fn(&ne_fn, false, vec![x, y], ne_b));
                    let fields = vec![closure(eq_fn, vec![]), closure(ne_fn, vec![])];
                    self.funcs.push(simple_fn(
                        sym,
                        true,
                        dicts,
                        make_con(info.tag, info.ctor_sym, fields),
                    ));
                    return;
                }
                let eq_fn = format!("{sym}__eq");
                let ne_fn = format!("{sym}__ne");
                if ty_name == "Fin" {
                    let fz = self.ctors.get_or_register("FZ", 0);
                    let fs = self.ctors.get_or_register("FS", 1);
                    let xp = self.fresh.fresh("_x1");
                    let yp = self.fresh.fresh("_y1");
                    let eq_b = case_expr(
                        var(&x),
                        vec![
                            FrontendAlt {
                                tag: fz,
                                ctor_name: "FZ".to_owned(),
                                bindings: Vec::new(),
                                body: case_expr(
                                    var(&y),
                                    vec![FrontendAlt {
                                        tag: fz,
                                        ctor_name: "FZ".to_owned(),
                                        bindings: Vec::new(),
                                        body: bool_lit(true),
                                    }],
                                    Some(bool_lit(false)),
                                ),
                            },
                            FrontendAlt {
                                tag: fs,
                                ctor_name: "FS".to_owned(),
                                bindings: vec![xp.clone()],
                                body: case_expr(
                                    var(&y),
                                    vec![FrontendAlt {
                                        tag: fs,
                                        ctor_name: "FS".to_owned(),
                                        bindings: vec![yp.clone()],
                                        body: app(&eq_fn, vec![var(&xp), var(&yp)]),
                                    }],
                                    Some(bool_lit(false)),
                                ),
                            },
                        ],
                        None,
                    );
                    let ne_b = if_else(
                        app(&eq_fn, vec![var(&x), var(&y)]),
                        bool_lit(false),
                        bool_lit(true),
                    );
                    self.funcs
                        .push(simple_fn(&eq_fn, false, vec![x.clone(), y.clone()], eq_b));
                    self.funcs.push(simple_fn(&ne_fn, false, vec![x, y], ne_b));
                } else {
                    for (f, op) in [(&eq_fn, "=="), (&ne_fn, "/=")] {
                        let body = self.compare(op, number, var(&x), var(&y));
                        self.funcs
                            .push(simple_fn(f, false, vec![x.clone(), y.clone()], body));
                    }
                }
                self.funcs.push(simple_fn(
                    sym,
                    true,
                    dicts,
                    make_con(
                        info.tag,
                        info.ctor_sym,
                        vec![closure(eq_fn, vec![]), closure(ne_fn, vec![])],
                    ),
                ));
            }
            "Ord" => {
                let x = self.fresh.fresh("_x");
                let y = self.fresh.fresh("_y");
                let cmp_fn = format!("{sym}__compare");
                let cmp_body = if ty_name == "Fin" {
                    let fz = self.ctors.get_or_register("FZ", 0);
                    let fs = self.ctors.get_or_register("FS", 1);
                    let xp = self.fresh.fresh("_x1");
                    let yp = self.fresh.fresh("_y1");
                    case_expr(
                        var(&x),
                        vec![
                            FrontendAlt {
                                tag: fz,
                                ctor_name: "FZ".to_owned(),
                                bindings: Vec::new(),
                                body: case_expr(
                                    var(&y),
                                    vec![FrontendAlt {
                                        tag: fz,
                                        ctor_name: "FZ".to_owned(),
                                        bindings: Vec::new(),
                                        body: make_con(eq_tag, "EQ", Vec::new()),
                                    }],
                                    Some(make_con(lt_tag, "LT", Vec::new())),
                                ),
                            },
                            FrontendAlt {
                                tag: fs,
                                ctor_name: "FS".to_owned(),
                                bindings: vec![xp.clone()],
                                body: case_expr(
                                    var(&y),
                                    vec![
                                        FrontendAlt {
                                            tag: fz,
                                            ctor_name: "FZ".to_owned(),
                                            bindings: Vec::new(),
                                            body: make_con(gt_tag, "GT", Vec::new()),
                                        },
                                        FrontendAlt {
                                            tag: fs,
                                            ctor_name: "FS".to_owned(),
                                            bindings: vec![yp.clone()],
                                            body: app(&cmp_fn, vec![var(&xp), var(&yp)]),
                                        },
                                    ],
                                    None,
                                ),
                            },
                        ],
                        None,
                    )
                } else if ty_name == "String" {
                    let cmp_loop = "__bi_strcmp_loop";
                    if self.rt_emitted.borrow_mut().insert(cmp_loop.to_owned()) {
                        let ls = self.fresh.fresh("_s1");
                        let rs = self.fresh.fresh("_s2");
                        let ix = self.fresh.fresh("_i");
                        let ll = self.fresh.fresh("_l1");
                        let rl = self.fresh.fresh("_l2");
                        let c1 = self.fresh.fresh("_c1");
                        let c2 = self.fresh.fresh("_c2");
                        let step = let_in(
                            &c1,
                            prim(PrimOp::StrByteAt, vec![var(&ls), var(&ix)]),
                            let_in(
                                &c2,
                                prim(PrimOp::StrByteAt, vec![var(&rs), var(&ix)]),
                                if_else(
                                    prim(PrimOp::Lt, vec![var(&c1), var(&c2)]),
                                    make_con(lt_tag, "LT", vec![]),
                                    if_else(
                                        prim(PrimOp::Gt, vec![var(&c1), var(&c2)]),
                                        make_con(gt_tag, "GT", vec![]),
                                        app(
                                            cmp_loop,
                                            vec![
                                                var(&ls),
                                                var(&rs),
                                                prim(
                                                    PrimOp::Add,
                                                    vec![var(&ix), mimoid_lang_common::ir::int(1)],
                                                ),
                                                var(&ll),
                                                var(&rl),
                                            ],
                                        ),
                                    ),
                                ),
                            ),
                        );
                        let lbody = if_else(
                            prim(PrimOp::Ge, vec![var(&ix), var(&ll)]),
                            if_else(
                                prim(PrimOp::Ge, vec![var(&ix), var(&rl)]),
                                make_con(eq_tag, "EQ", vec![]),
                                make_con(lt_tag, "LT", vec![]),
                            ),
                            if_else(
                                prim(PrimOp::Ge, vec![var(&ix), var(&rl)]),
                                make_con(gt_tag, "GT", vec![]),
                                step,
                            ),
                        );
                        self.funcs.push(simple_fn(
                            cmp_loop,
                            false,
                            vec![ls, rs, ix, ll, rl],
                            lbody,
                        ));
                    }
                    app(
                        cmp_loop,
                        vec![
                            var(&x),
                            var(&y),
                            mimoid_lang_common::ir::int(0),
                            prim(PrimOp::StrLen, vec![var(&x)]),
                            prim(PrimOp::StrLen, vec![var(&y)]),
                        ],
                    )
                } else {
                    let less = self.compare("<", number, var(&x), var(&y));
                    let equal = self.compare("==", number, var(&x), var(&y));
                    if_else(
                        less,
                        make_con(lt_tag, "LT", vec![]),
                        if_else(
                            equal,
                            make_con(eq_tag, "EQ", vec![]),
                            make_con(gt_tag, "GT", vec![]),
                        ),
                    )
                };
                self.funcs.push(simple_fn(
                    &cmp_fn,
                    false,
                    vec![x.clone(), y.clone()],
                    cmp_body,
                ));
                let eq_dict_sym = format!("__bi_Eq_{ty_name}");
                self.ensure_builtin_dict(&Dict::Instance {
                    symbol: eq_dict_sym.clone(),
                    args: Vec::new(),
                });
                let self_call = app(sym, vec![]);
                let mut fields = vec![app(eq_dict_sym, vec![]), closure(cmp_fn, vec![])];
                for dsym in [
                    "__bd_Ord_lt",
                    "__bd_Ord_gt",
                    "__bd_Ord_le",
                    "__bd_Ord_ge",
                    "__bd_Ord_max",
                    "__bd_Ord_min",
                ] {
                    self.ensure_builtin_default(dsym);
                    let mfn = format!("{sym}_{dsym}");
                    self.funcs.push(simple_fn(
                        &mfn,
                        false,
                        vec![x.clone(), y.clone()],
                        app(dsym, vec![self_call.clone(), var(&x), var(&y)]),
                    ));
                    fields.push(closure(mfn, vec![]));
                }
                self.funcs.push(simple_fn(
                    sym,
                    true,
                    dicts,
                    make_con(info.tag, info.ctor_sym, fields),
                ));
            }
            "Show" => {
                let x = self.fresh.fresh("_x");
                let sh_fn = format!("{sym}__show");
                let sp_fn = format!("{sym}__showPrec");
                let sh_body = match ty_name {
                    "String" => self.show_string(var(&x)),
                    "Char" => self.show_char(&x),
                    "Bool" => if_else(var(&x), str_lit("True"), str_lit("False")),
                    "Double" => self.show_double(var(&x)),
                    _ => self.show_integer(number, var(&x)),
                };
                self.funcs
                    .push(simple_fn(&sh_fn, false, vec![x.clone()], sh_body));
                let p = self.fresh.fresh("_p");
                let shown = app(&sh_fn, vec![var(&x)]);
                let shown = match ty_name {
                    "String" | "Char" | "Bool" => shown,
                    _ => self.show_number(&p, shown),
                };
                self.funcs
                    .push(simple_fn(&sp_fn, false, vec![p, x.clone()], shown));
                self.funcs.push(simple_fn(
                    sym,
                    true,
                    dicts,
                    make_con(
                        info.tag,
                        info.ctor_sym,
                        vec![closure(sh_fn, vec![]), closure(sp_fn, vec![])],
                    ),
                ));
            }
            _ => {}
        }
    }

    /// The value of method `index` of `iface` from `dict`.
    pub(super) fn method_value(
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

    fn lower_postfix_fn(
        &mut self,
        sym: &str,
        dicts: &[Dict],
        args: Vec<TypedExpr>,
        mode: IoMode,
    ) -> TypedExpr {
        let f = self.tables.fn_types.get(sym).cloned();
        let mask = f
            .as_ref()
            .and_then(|ft| erasure_mask_of(&ft.ty))
            .unwrap_or_default();
        let res_ty = f
            .as_ref()
            .map(|ft| result_ty(&ft.ty).clone())
            .unwrap_or(Ty::Undetermined);
        let returns_io = self.fn_returns_io(sym);
        let ndicts = dicts.len();
        let mut a_exprs: Vec<FrontendExpr> =
            dicts.iter().map(|d| self.lower_dict_expr(d)).collect();
        a_exprs.extend(args.iter().map(|a| a.expr.clone()));
        let explicit_arity = if mask.is_empty() {
            args.len().max(1)
        } else {
            mask.len()
        };
        let total = ndicts + explicit_arity;
        let full_mask: Vec<bool> = std::iter::repeat_n(false, ndicts)
            .chain(mask.iter().copied())
            .collect();
        let expr = if full_mask.contains(&true) {
            self.masked_call_io(sym, a_exprs, total, &full_mask, returns_io, mode)
        } else if a_exprs.is_empty() {
            self.eta_closure_io(sym, Vec::new(), total, returns_io)
        } else if a_exprs.len() < total {
            let rem = total - a_exprs.len();
            self.partial_app_io(sym, a_exprs, Vec::new(), rem, returns_io)
        } else if a_exprs.len() == total {
            if returns_io {
                match mode {
                    IoMode::Run => app(sym.to_owned(), a_exprs),
                    IoMode::Make => self.wrap_io_call(sym, a_exprs),
                }
            } else {
                let e = app(sym.to_owned(), a_exprs);
                if mode == IoMode::Run {
                    self.run_action(e)
                } else {
                    e
                }
            }
        } else {
            let mut it = a_exprs.into_iter();
            let head_args: Vec<FrontendExpr> = (&mut it).take(total).collect();
            let call = call_closure(app(sym.to_owned(), head_args), it.collect());
            if mode == IoMode::Run {
                self.run_action(call)
            } else {
                call
            }
        };
        if args.len() < explicit_arity {
            TypedExpr::scalar(expr)
        } else {
            typed(expr, &res_ty)
        }
    }

    /// A name the checker decided (a projection, method, or postfix function), applied to `args`.
    pub(super) fn lower_decided_name(
        &mut self,
        nm: &CstNode,
        args: Vec<TypedExpr>,
        mode: IoMode,
    ) -> Option<Result<TypedExpr, String>> {
        self.lower_decided_name_with_braces(nm, args, &[], &BTreeMap::new(), &BTreeSet::new(), mode)
    }

    pub(super) fn lower_decided_name_with_braces(
        &mut self,
        nm: &CstNode,
        mut args: Vec<TypedExpr>,
        braces: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Option<Result<TypedExpr, String>> {
        match self.decision(nm)? {
            Decision::Field { record } => Some(self.lower_projection(nm, &record, args, mode)),
            Decision::PostfixFn { sym, dicts } => {
                Some(Ok(self.lower_postfix_fn(&sym, &dicts, args, mode)))
            }
            Decision::Method { iface, index, dict } => {
                let (v, mty) = self.method_value(&iface, index, &dict)?;
                let m_imps = self
                    .tables
                    .ifaces
                    .get(&iface)
                    .and_then(|i| i.method_implicits.get(index))
                    .cloned()
                    .unwrap_or_default();
                let passed_imps: Vec<(usize, super::implicits::ImplicitParam)> =
                    m_imps.iter().cloned().enumerate().collect();
                if args.is_empty()
                    && let Some(kept_imps) = self
                        .decisions
                        .kept_fn_implicits
                        .get(&nm.span.start.offset)
                        .cloned()
                {
                    let exp_arity = explicit_arity(&mty);
                    return Some(self.lower_kept_fn_closure(
                        nm,
                        &kept_imps,
                        &m_imps,
                        &passed_imps,
                        Vec::new(),
                        Some(&mty),
                        braces,
                        exp_arity,
                        None,
                        None,
                        Some(v),
                        env,
                        scope,
                    ));
                }
                let (imp_exprs, lets) = match self.lower_passed_implicits(
                    nm,
                    &passed_imps,
                    &m_imps,
                    Some(&mty),
                    braces,
                    &mut args,
                    env,
                    scope,
                ) {
                    Ok(pair) => pair,
                    Err(e) => return Some(Err(e)),
                };
                let wrap = |e: FrontendExpr| {
                    lets.into_iter()
                        .rev()
                        .fold(e, |acc, (name, val)| let_in(name, val, acc))
                };
                let raw = clean_idr_name(nm);
                if iface.rsplit('.').next() == Some("Functor")
                    && matches!(raw.as_str(), "$>" | "<$")
                    && args.len() == 2
                {
                    let mut it = args.into_iter();
                    let (first, second) = (it.next().unwrap(), it.next().unwrap());
                    let (fa, val) = if raw == "$>" {
                        (first.expr, second.expr)
                    } else {
                        (second.expr, first.expr)
                    };
                    let val_name = self.fresh.fresh("_v");
                    let x = self.fresh.fresh("_x");
                    let scope = BTreeSet::from([val_name.clone()]);
                    let const_val = self.lift_closure(vec![x], var(&val_name), &scope);
                    let res = result_ty(&mty).clone();
                    let call = let_in(&val_name, val, call_closure(v, vec![const_val, fa]));
                    let expr = if mode == IoMode::Run {
                        self.run_action(call)
                    } else {
                        call
                    };
                    return Some(Ok(typed(expr, &res)));
                }
                if iface.rsplit('.').next() == Some("Show")
                    && matches!(raw.as_str(), "print" | "printLn")
                {
                    return Some(Ok(self.lower_print(v, raw == "printLn", args, mode)));
                }
                if iface.rsplit('.').next() == Some("Show")
                    && raw.rsplit('.').next() == Some("showArg")
                {
                    let app_tag = self.ctors.get_or_register("App", 0);
                    let app_prec = make_con(app_tag, "App", Vec::new());
                    let given = args.into_iter().next().map(|a| a.expr);
                    let text_of = |sp_expr: FrontendExpr, val: FrontendExpr| {
                        let shown = call_closure(sp_expr, vec![app_prec.clone(), val]);
                        prim(PrimOp::Append, vec![str_lit(" "), shown])
                    };
                    let expr = if let Some(val) = given {
                        text_of(v, val)
                    } else {
                        let sp = self.fresh.fresh("_sp");
                        let x = self.fresh.fresh("_x");
                        let scope = BTreeSet::from([sp.clone()]);
                        let lam =
                            self.lift_closure(vec![x.clone()], text_of(var(&sp), var(&x)), &scope);
                        let_in(&sp, v, lam)
                    };
                    return Some(Ok(TypedExpr::text(expr)));
                }
                if iface.rsplit('.').next() == Some("Eq")
                    && raw.rsplit('.').next() == Some("elemIndex")
                {
                    let written = nm.collect_text();
                    let is_vect =
                        matches!(written.trim(), "Data.Vect.elemIndex" | "Vect.elemIndex")
                            || (self.imports.stdlib.contains("Data.Vect")
                                && !self.imports.stdlib.contains("Data.List"));
                    let helper = self.ensure_rt_elem_index(is_vect);
                    let mut all = vec![v];
                    all.extend(args.into_iter().map(|a| a.expr));
                    let e = if all.len() == 3 {
                        app(helper, all)
                    } else {
                        self.partial_app(&helper, all, Vec::new(), 3)
                    };
                    return Some(Ok(TypedExpr::scalar(e)));
                }
                let res = result_ty(&mty).clone();
                let exp_arity = explicit_arity(&mty);
                if args.is_empty() && imp_exprs.is_empty() {
                    let expr = if mode == IoMode::Run && exp_arity == 0 {
                        self.run_action(v)
                    } else {
                        v
                    };
                    Some(Ok(typed(expr, &mty)))
                } else if args.is_empty() && exp_arity > 0 {
                    let mut all_bind: Vec<(String, FrontendExpr)> =
                        Vec::with_capacity(imp_exprs.len());
                    let mut imp_vars = Vec::with_capacity(imp_exprs.len());
                    let mut cscope = BTreeSet::new();
                    for ie in imp_exprs {
                        let tmp = self.fresh.fresh("_mi");
                        cscope.insert(tmp.clone());
                        imp_vars.push(var(&tmp));
                        all_bind.push((tmp, ie));
                    }
                    let fv = self.fresh.fresh("_mv");
                    cscope.insert(fv.clone());
                    let ps: Vec<String> = (0..exp_arity)
                        .map(|i| self.fresh.fresh(&format!("_mp{i}")))
                        .collect();
                    imp_vars.extend(ps.iter().map(var));
                    let body = call_closure(var(&fv), imp_vars);
                    let lam = self.lift_closure(ps, body, &cscope);
                    let mut wrapped = let_in(fv, v, lam);
                    for (name, val) in all_bind.into_iter().rev() {
                        wrapped = let_in(name, val, wrapped);
                    }
                    Some(Ok(typed(wrap(wrapped), &mty)))
                } else {
                    let mut call_args = imp_exprs;
                    call_args.extend(args.into_iter().map(|a| a.expr));
                    let call = call_closure(v, call_args);
                    let expr = if mode == IoMode::Run {
                        self.run_action(call)
                    } else {
                        call
                    };
                    Some(Ok(typed(wrap(expr), &res)))
                }
            }
            _ => None,
        }
    }

    /// `print x` or `printLn x` with the `show` of the type of `x`.
    fn lower_print(
        &mut self,
        show: FrontendExpr,
        line: bool,
        args: Vec<TypedExpr>,
        mode: IoMode,
    ) -> TypedExpr {
        let mut args = args.into_iter();
        let given = args.next().map(|a| a.expr);
        let print_of = |ctx: &mut Self, sh: FrontendExpr, val: FrontendExpr| {
            let text = call_closure(sh, vec![val]);
            if line {
                mimoid_lang_common::ir::rt_println(text, &mut ctx.fresh)
            } else {
                mimoid_lang_common::ir::rt_putstr(text)
            }
        };
        TypedExpr::scalar(match given {
            Some(val) if mode == IoMode::Run => print_of(self, show, val),
            Some(val) => {
                let sh = self.fresh.fresh("_sh");
                let av = self.fresh.fresh("_x");
                let io = self.fresh.fresh("_io");
                let scope = BTreeSet::from([sh.clone(), av.clone()]);
                let body = print_of(self, var(&sh), var(&av));
                let act = self.lift_closure(vec![io], body, &scope);
                let_in(&sh, show, let_in(&av, val, act))
            }
            None => {
                let sh = self.fresh.fresh("_sh");
                let x = self.fresh.fresh("_x");
                let io = self.fresh.fresh("_io");
                let body = print_of(self, var(&sh), var(&x));
                let inner_scope = BTreeSet::from([sh.clone(), x.clone()]);
                let act = self.lift_closure(vec![io], body, &inner_scope);
                let lam = self.lift_closure(vec![x], act, &BTreeSet::from([sh.clone()]));
                let_in(&sh, show, lam)
            }
        })
    }

    fn lower_projection(
        &mut self,
        nm: &CstNode,
        record: &str,
        args: Vec<TypedExpr>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let t = self.tables.clone();
        let f = field_name(nm);
        let pair = match record {
            "Pair" => Some((TAG_TUPLE2, "_Tuple2")),
            "DPair" => Some((self.ctors.get_or_register("MkDPair", 2), "MkDPair")),
            _ => None,
        };
        if let Some((tag, ctor)) = pair.filter(|_| !t.records.contains_key(record)) {
            let alt = self.part_alt(f == "fst", tag, ctor);
            let mut args = args.into_iter().map(|a| a.expr);
            let Some(first) = args.next() else {
                let p = self.fresh.fresh("_p");
                let body = case_expr(var(&p), vec![alt], None);
                let f = self.lift_closure(vec![p], body, &BTreeSet::new());
                return Ok(TypedExpr::scalar(f));
            };
            let part = case_expr(first, vec![alt], None);
            let rest: Vec<FrontendExpr> = args.collect();
            let expr = if rest.is_empty() {
                part
            } else {
                call_closure(part, rest)
            };
            let expr = if mode == IoMode::Run {
                self.run_action(expr)
            } else {
                expr
            };
            return Ok(TypedExpr::scalar(expr));
        }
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
        let no_rest = rest.is_empty();
        let expr = if no_rest { v } else { call_closure(v, rest) };
        if mode == IoMode::Run {
            return Ok(TypedExpr::scalar(self.run_action(expr)));
        }
        Ok(if no_rest {
            typed(expr, &fty)
        } else {
            TypedExpr::scalar(expr)
        })
    }

    /// `e.f` after `e` is lowered.
    pub(super) fn lower_postfix_proj(
        &mut self,
        pp: &CstNode,
        base: TypedExpr,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        match self.decision(pp) {
            Some(Decision::Field { record }) => {
                self.lower_projection(pp, &record, vec![base], mode)
            }
            Some(Decision::PostfixFn { sym, dicts }) => {
                Ok(self.lower_postfix_fn(&sym, &dicts, vec![base], mode))
            }
            _ => self.refuse(
                pp,
                &format!("cannot determine the type for `{}`", field_name(pp)),
            ),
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
            let message = format!("cannot determine the type for `{first}`");
            return Ok(self.refuse(rec, &message)?.expr);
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
        if !has_record_body(rd) {
            return;
        }
        let Some(name) = rd
            .child_rule("RecordBody")
            .and_then(|b| b.child_rule("DataTypeName"))
            .map(clean_idr_name)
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
            if let Some(lhs) = extract_clause_lhs(d, &self.fixities) {
                match groups.last_mut() {
                    Some((g, v)) if *g == lhs.head => v.push(d),
                    _ => groups.push((lhs.head, vec![d])),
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
            let mty = info.iface.methods[i].1.clone();
            let mimps = info
                .method_implicits
                .get(i)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            self.lower_method_fn(
                &sym,
                &clauses,
                k,
                vec!["_dict0".to_owned()],
                &[],
                &BTreeMap::new(),
                &mty,
                mimps,
            )?;
        }
        Ok(())
    }

    /// A function `sym(dicts..., args...)` from method clauses; `k` is the method's
    /// number of explicit arguments, used when the clauses take fewer.
    #[allow(clippy::too_many_arguments)]
    fn lower_method_fn(
        &mut self,
        sym: &str,
        clauses: &[&CstNode],
        k: usize,
        dicts: Vec<String>,
        vc_params: &[String],
        vc_env: &BTreeMap<String, Binding>,
        mty: &Ty,
        imps: &[super::implicits::ImplicitParam],
    ) -> Result<(), String> {
        let mut method_env = super::erased_implicit_env(mty);
        method_env.extend(vc_env.clone());
        let passed_imps: Vec<(usize, super::implicits::ImplicitParam)> =
            imps.iter().cloned().enumerate().collect();
        let mut imp_vars = Vec::with_capacity(passed_imps.len());
        let mut scope: BTreeSet<String> = dicts.iter().cloned().collect();
        scope.extend(vc_params.iter().cloned());
        for (i, imp) in &passed_imps {
            let iv = self.fresh.fresh(&format!("_{}_imp{i}", clean_sym(sym)));
            method_env.insert(
                imp.name.clone(),
                Binding::Val {
                    var: iv.clone(),
                    is_float: matches!(imp.ty, Ty::Con(ref c) if c == "Double"),
                },
            );
            scope.insert(iv.clone());
            imp_vars.push(iv);
        }
        let n = clauses
            .first()
            .and_then(|c| extract_clause_lhs(c, &self.fixities))
            .map_or(0, |l| l.explicit_arity());
        let prev = std::mem::replace(&mut self.dict_params, dicts.clone());
        let pvars: Vec<String> = (0..n)
            .map(|i| self.fresh.fresh(&format!("_{}_m{i}", clean_sym(sym))))
            .collect();
        scope.extend(pvars.iter().cloned());
        self.erase_params(&pvars, mty);
        let imp_is_float: Vec<bool> = passed_imps
            .iter()
            .map(|(_, imp)| matches!(imp.ty, Ty::Con(ref c) if c == "Double"))
            .collect();
        let imps_only: Vec<super::implicits::ImplicitParam> =
            passed_imps.iter().map(|(_, imp)| imp.clone()).collect();
        let (params, body) = if n < k && clauses.len() == 1 {
            let extra: Vec<String> = (n..k)
                .map(|i| self.fresh.fresh(&format!("_me{i}")))
                .collect();
            scope.extend(extra.iter().cloned());
            let body = self.lower_clause_applied_with_implicits(
                clauses[0],
                &pvars,
                &imp_vars,
                &passed_imps,
                &extra,
                &method_env,
                &scope,
                IoMode::Make,
            )?;
            let mut ps = pvars;
            ps.extend(extra);
            (ps, body)
        } else {
            let body = self.lower_clause_list_with_implicits(
                clauses,
                &imps_only,
                &imp_vars,
                &imp_is_float,
                &pvars,
                &[],
                &method_env,
                &scope,
                IoMode::Make,
            )?;
            (pvars, body)
        };
        self.dict_params = prev;
        let mut full = dicts;
        full.extend(vc_params.iter().cloned());
        full.extend(imp_vars);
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
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        self.lower_clause_applied_with_implicits(
            clause,
            pvars,
            &[],
            &[],
            extra,
            outer_env,
            scope,
            mode,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_clause_applied_with_implicits(
        &mut self,
        clause: &CstNode,
        pvars: &[String],
        imp_vars: &[String],
        passed_imps: &[(usize, super::implicits::ImplicitParam)],
        extra: &[String],
        outer_env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let ca = clause.child_rule("ClauseAt").ok_or("clause")?;
        let rhs = ca.child_rule("ParseRHS").ok_or("clause")?;
        let mut pats = self.extract_clause_arg_pats(ca)?;
        self.drop_erased(&mut pats, pvars);
        let has_imp_pat = !passed_imps.is_empty()
            && extract_clause_lhs_from_ca(ca.child_rule("Clause").unwrap_or(ca), &self.fixities)
                .is_some_and(|lhs| {
                    let bmap = super::implicits::lhs_brace_map(&lhs);
                    passed_imps
                        .iter()
                        .any(|(_, imp)| matches!(bmap.get(&imp.name), Some(Some(_))))
                });
        let imps_only: Vec<super::implicits::ImplicitParam> =
            passed_imps.iter().map(|(_, imp)| imp.clone()).collect();
        let imp_is_float: Vec<bool> = imps_only
            .iter()
            .map(|imp| matches!(imp.ty, Ty::Con(ref c) if c == "Double"))
            .collect();
        if !pats.iter().all(|p| matches!(p, Pat::Var(_) | Pat::Wild)) || has_imp_pat {
            let f = self.lower_clause_list_with_implicits(
                &[clause],
                &imps_only,
                imp_vars,
                &imp_is_float,
                pvars,
                &[],
                outer_env,
                scope,
                IoMode::Make,
            )?;
            let call = call_closure(f, extra.iter().map(var).collect());
            return Ok(if mode == IoMode::Run {
                self.run_action(call)
            } else {
                call
            });
        }
        let (mut env, tested) = self.with_implicit_names_excluding(ca, outer_env, &imps_only);
        self.check_tested(&[(tested, &pats)])?;
        if let Some(lhs) =
            extract_clause_lhs_from_ca(ca.child_rule("Clause").unwrap_or(ca), &self.fixities)
        {
            let bmap = super::implicits::lhs_brace_map(&lhs);
            for (iv, (_, imp)) in imp_vars.iter().zip(passed_imps) {
                if let Some(Some(_)) = bmap.get(&imp.name) {
                    continue;
                }
                env.insert(
                    imp.name.clone(),
                    Binding::Val {
                        var: iv.clone(),
                        is_float: matches!(imp.ty, Ty::Con(ref c) if c == "Double"),
                    },
                );
            }
        }
        for (p, v) in pats.iter().zip(pvars) {
            if let Pat::Var(raw) = p {
                super::erased::bind(&mut env, raw, v, false);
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
        if rhs.child_rule("WithStart").is_some() {
            let frame = super::with::Frame {
                lhs: ca,
                pats: &[],
                params: pvars,
                param_is_float: &[],
                outer: outer_env,
            };
            let f = self.lower_with(ca, &frame, &env, scope, IoMode::Make)?;
            let call = call_closure(f, extra_args.into_iter().map(|a| a.expr).collect());
            return Ok(if mode == IoMode::Run {
                self.run_action(call)
            } else {
                call
            });
        }
        let Some(te) = rhs.child_rule("TypeExpr") else {
            return self.lower_parse_rhs_in(rhs, &env, scope, mode);
        };
        if let Some(ae) = te
            .child_rule("Expr")
            .and_then(|e| e.child_rule("OpExpr"))
            .and_then(|o| o.child_rule("OpExprBase"))
            .filter(|o| o.child_rule("OpTail").is_none())
            .and_then(|o| o.child_rule("AppExpr"))
            .filter(|a| a.child_rule("SimpleExpr").is_some())
        {
            return Ok(self
                .lower_app_expr_extra(ae, &env, scope, extra_args, mode)?
                .expr);
        }
        let f = self.lower_type_expr(te, &env, scope)?.expr;
        let call = call_closure(f, extra_args.into_iter().map(|a| a.expr).collect());
        Ok(if mode == IoMode::Run {
            self.run_action(call)
        } else {
            call
        })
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
        let impl_vcs = t.impl_value_contexts.get(&sym).cloned().unwrap_or_default();
        let vc_params: Vec<String> = (0..impl_vcs.len()).map(|i| format!("_vc{i}")).collect();
        let mut vc_env: BTreeMap<String, Binding> = BTreeMap::new();
        for (vc, param) in impl_vcs.iter().zip(&vc_params) {
            if let Some(name) = &vc.name {
                vc_env.insert(
                    name.clone(),
                    Binding::Val {
                        var: param.clone(),
                        is_float: matches!(vc.ty, Ty::Con(ref c) if c == "Double"),
                    },
                );
            }
        }
        let mut full_params = dicts.clone();
        full_params.extend(vc_params.iter().cloned());
        let prev = std::mem::replace(&mut self.dict_params, dicts.clone());
        let mut fields = Vec::new();
        match self.decision(idecl) {
            Some(Decision::Dicts(ds)) => {
                for d in &ds {
                    fields.push(self.lower_dict_expr(d));
                }
            }
            Some(Decision::Supers(sds)) => {
                for sd in &sds {
                    fields.push(self.lower_super_dict(sd, &vc_params));
                }
            }
            _ => {}
        }
        let defs = impl_defs(h.body, &self.fixities);
        let self_dict = app(sym.clone(), full_params.iter().map(var).collect());
        for (i, (m, mty)) in info.iface.methods.iter().enumerate() {
            let k = explicit_arity(mty);
            let msym = format!("{sym}__{}", symbol_part(m));
            let mimps = info
                .method_implicits
                .get(i)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            match defs.iter().find(|(n, _)| n == m) {
                Some((_, clauses)) => {
                    let n = extract_clause_lhs(clauses[0], &self.fixities)
                        .map_or(0, |l| l.explicit_arity());
                    if mimps.is_empty() && n == 0 && (k == 0 || clauses.len() > 1) {
                        let scope: BTreeSet<String> = full_params.iter().cloned().collect();
                        let mut method_env = super::erased_implicit_env(mty);
                        method_env.extend(vc_env.clone());
                        let v = self.lower_clause_list(clauses, &[], &[], &method_env, &scope)?;
                        fields.push(v);
                    } else {
                        self.lower_method_fn(
                            &msym,
                            clauses,
                            k,
                            dicts.clone(),
                            &vc_params,
                            &vc_env,
                            mty,
                            mimps,
                        )?;
                        self.dict_params = dicts.clone();
                        fields.push(closure(msym, full_params.iter().map(var).collect()));
                    }
                }
                None => match info.defaults.get(i).cloned().flatten() {
                    Some(dsym) if k > 0 || !mimps.is_empty() => {
                        self.ensure_builtin_default(&dsym);
                        let imp_args: Vec<String> = (0..mimps.len())
                            .map(|j| self.fresh.fresh(&format!("_di{j}")))
                            .collect();
                        let args: Vec<String> = (0..k)
                            .map(|j| self.fresh.fresh(&format!("_da{j}")))
                            .collect();
                        let mut call = vec![self_dict.clone()];
                        call.extend(imp_args.iter().map(var));
                        call.extend(args.iter().map(var));
                        let mut params = full_params.clone();
                        params.extend(imp_args);
                        params.extend(args);
                        self.funcs
                            .push(simple_fn(msym.clone(), true, params, app(dsym, call)));
                        fields.push(closure(msym, full_params.iter().map(var).collect()));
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
            full_params,
            make_con(info.tag, info.ctor_sym.clone(), fields),
        ));
        Ok(())
    }

    fn lower_super_dict(&mut self, sd: &SuperDict, vc_params: &[String]) -> FrontendExpr {
        if sd.value_args.is_empty() {
            return self.lower_dict_expr(&sd.dict);
        }
        match &sd.dict {
            Dict::Instance { symbol, args } => {
                let mut call_args: Vec<FrontendExpr> =
                    args.iter().map(|a| self.lower_dict_expr(a)).collect();
                for va in &sd.value_args {
                    match va {
                        ValueArg::Direct(idx) => {
                            call_args.push(var(vc_params.get(*idx).cloned().unwrap_or_default()));
                        }
                        ValueArg::HintCall { sym, dicts, arg } => {
                            let mut hargs: Vec<FrontendExpr> =
                                dicts.iter().map(|d| self.lower_dict_expr(d)).collect();
                            hargs.push(var(vc_params.get(*arg).cloned().unwrap_or_default()));
                            call_args.push(app(sym.clone(), hargs));
                        }
                    }
                }
                app(symbol.clone(), call_args)
            }
            _ => self.lower_dict_expr(&sd.dict),
        }
    }

    pub(super) fn lower_run_elab_decl(&mut self, red: &CstNode) {
        let t = self.tables.clone();
        let Some(derived) = t.derived_impls.get(&red.span.start.offset).cloned() else {
            return;
        };
        for d in derived {
            let Some(info) = t.ifaces.get(&d.iface).cloned() else {
                continue;
            };
            let di = if let Some(data) = t.data_defs.get(&d.target) {
                data.clone()
            } else if let Some(r) = t.records.get(&d.target) {
                DataInfo {
                    name: r.name.clone(),
                    params: r.params.clone(),
                    implicit_params: Vec::new(),
                    ctors: vec![DataCtorInfo {
                        name: r
                            .ctor_sym
                            .rsplit('.')
                            .next()
                            .unwrap_or(&r.ctor_sym)
                            .to_owned(),
                        sym: r.ctor_sym.clone(),
                        tag: r.tag,
                        arg_tys: r.fields.iter().map(|(_, ty)| ty.clone()).collect(),
                    }],
                }
            } else {
                continue;
            };
            let short_i = d.iface.rsplit('.').next().unwrap_or(&d.iface);
            self.emit_derived_dict(&d.symbol, &di, &info, &d.context, short_i);
        }
    }

    fn emit_derived_dict(
        &mut self,
        sym: &str,
        di: &DataInfo,
        info: &IfaceInfo,
        context: &[Constraint],
        short_iface: &str,
    ) {
        let t = self.tables.clone();
        let dicts: Vec<String> = (0..context.len()).map(|i| format!("_dict{i}")).collect();
        let prev = std::mem::replace(&mut self.dict_params, dicts.clone());
        let interfaces = t.interfaces();
        let mut fields = Vec::new();
        let target_ty = Ty::apps(
            Ty::Con(di.name.clone()),
            di.params.iter().map(|p| Ty::var(p)).collect(),
        );
        let subst_map: BTreeMap<String, Ty> = info
            .iface
            .params
            .first()
            .map(|p| (p.clone(), target_ty.clone()))
            .into_iter()
            .collect();
        for sup in &info.iface.supers {
            let c = Constraint {
                iface: sup.iface.clone(),
                args: sup.args.iter().map(|a| a.subst_vars(&subst_map)).collect(),
            };
            let d = resolve_in(&t.instances, &interfaces, context, &Subst::new(), &c)
                .map(|dict| self.lower_dict_expr(&dict))
                .unwrap_or_else(|_| unit()); // ADR 0307: the checker reports a missing parent
            fields.push(d);
        }
        let dict_captures: Vec<FrontendExpr> = dicts.iter().map(var).collect();
        let self_dict = app(sym, dicts.iter().map(var).collect());
        for (mname, mty) in &info.iface.methods {
            let msym = format!("{sym}__{}", symbol_part(mname));
            let k = explicit_arity(mty);
            match (short_iface, mname.as_str()) {
                ("Eq", "==") => {
                    let x = self.fresh.fresh("_x");
                    let y = self.fresh.fresh("_y");
                    let body = self.derived_eq_body(di, &info.iface.name, &x, &y, &dicts);
                    let mut params = dicts.clone();
                    params.extend([x, y]);
                    self.funcs.push(simple_fn(&msym, false, params, body));
                    fields.push(closure(msym, dict_captures.clone()));
                }
                ("Eq", "/=") => {
                    let x = self.fresh.fresh("_x");
                    let y = self.fresh.fresh("_y");
                    let eq_msym = format!("{sym}__{}", symbol_part("=="));
                    let mut c_args = dict_captures.clone();
                    c_args.extend([var(&x), var(&y)]);
                    let body = if_else(app(eq_msym, c_args), bool_lit(false), bool_lit(true));
                    let mut params = dicts.clone();
                    params.extend([x, y]);
                    self.funcs.push(simple_fn(&msym, false, params, body));
                    fields.push(closure(msym, dict_captures.clone()));
                }
                ("Ord", "compare") => {
                    let x = self.fresh.fresh("_x");
                    let y = self.fresh.fresh("_y");
                    let body = self.derived_ord_body(di, &info.iface.name, &x, &y, &dicts);
                    let mut params = dicts.clone();
                    params.extend([x, y]);
                    self.funcs.push(simple_fn(&msym, false, params, body));
                    fields.push(closure(msym, dict_captures.clone()));
                }
                ("Ord", m) if matches!(m, "<" | ">" | "<=" | ">=" | "max" | "min") => {
                    let dsym = match m {
                        "<" => "__bd_Ord_lt",
                        ">" => "__bd_Ord_gt",
                        "<=" => "__bd_Ord_le",
                        ">=" => "__bd_Ord_ge",
                        "max" => "__bd_Ord_max",
                        _ => "__bd_Ord_min",
                    };
                    self.ensure_builtin_default(dsym);
                    let x = self.fresh.fresh("_x");
                    let y = self.fresh.fresh("_y");
                    let mut params = dicts.clone();
                    params.extend([x.clone(), y.clone()]);
                    self.funcs.push(simple_fn(
                        &msym,
                        false,
                        params,
                        app(dsym, vec![self_dict.clone(), var(&x), var(&y)]),
                    ));
                    fields.push(closure(msym, dict_captures.clone()));
                }
                ("Show", "show") => {
                    let x = self.fresh.fresh("_x");
                    let open_tag = self.ctors.get_or_register("Open", 0);
                    let mut c_args = dict_captures.clone();
                    c_args.push(make_con(open_tag, "Open", Vec::new()));
                    c_args.push(var(&x));
                    let body = app(format!("{sym}__showPrec"), c_args);
                    let mut params = dicts.clone();
                    params.extend([x]);
                    self.funcs.push(simple_fn(&msym, false, params, body));
                    fields.push(closure(msym, dict_captures.clone()));
                }
                ("Show", "showPrec") => {
                    let p = self.fresh.fresh("_p");
                    let x = self.fresh.fresh("_x");
                    let body = self.derived_show_body(di, &info.iface.name, &p, &x, &dicts);
                    let mut params = dicts.clone();
                    params.extend([p, x]);
                    self.funcs.push(simple_fn(&msym, false, params, body));
                    fields.push(closure(msym, dict_captures.clone()));
                }
                _ => {
                    if k == 0 {
                        fields.push(unit()); // ADR 0307: the value of `Generic` and `Meta`
                    } else {
                        let args: Vec<String> = (0..k)
                            .map(|j| self.fresh.fresh(&format!("_dm{j}")))
                            .collect();
                        let mut params = dicts.clone();
                        params.extend(args);
                        let message = format!("a derived `{mname}` is not supported");
                        let ret = mimoid_lang_common::ir::unsupported(&mut self.fresh, &message);
                        self.funcs.push(simple_fn(&msym, false, params, ret));
                        fields.push(closure(msym, dict_captures.clone()));
                    }
                }
            }
        }
        self.dict_params = prev;
        self.funcs.push(simple_fn(
            sym,
            true,
            dicts,
            make_con(info.tag, info.ctor_sym.clone(), fields),
        ));
    }

    /// The primitive operations of a class on the integer of a `Nat` of the prelude.
    fn is_nat(&self, di: &DataInfo) -> bool {
        di.name == "Nat" && self.is_nat_ctor("S") && di.ctors.iter().any(|c| c.sym == "S")
    }

    fn derived_field_dict(
        &mut self,
        ty: &Ty,
        iface_q: &str,
        params: &[String],
        dicts: &[String],
    ) -> Option<Dict> {
        if let Ty::Var(v) = ty
            && let Some(pos) = params.iter().position(|p| p == v)
            && pos < dicts.len()
        {
            return Some(Dict::Param(pos));
        }
        let t = self.tables.clone();
        let interfaces = t.interfaces();
        let context: Vec<Constraint> = params
            .iter()
            .map(|p| Constraint {
                iface: iface_q.to_owned(),
                args: vec![Ty::var(p)],
            })
            .collect();
        resolve_in(
            &t.instances,
            &interfaces,
            &context,
            &Subst::new(),
            &Constraint {
                iface: iface_q.to_owned(),
                args: vec![ty.clone()],
            },
        )
        .ok()
    }

    fn derived_eq_body(
        &mut self,
        di: &DataInfo,
        iface_q: &str,
        x: &str,
        y: &str,
        dicts: &[String],
    ) -> FrontendExpr {
        if di.ctors.is_empty() {
            return bool_lit(false);
        }
        if self.is_nat(di) {
            return prim(PrimOp::Eq, vec![var(x), var(y)]);
        }
        if is_unit(di) {
            return bool_lit(true);
        }
        let mut x_alts = Vec::with_capacity(di.ctors.len());
        for c in &di.ctors {
            let lx: Vec<String> = (0..c.arg_tys.len())
                .map(|j| self.fresh.fresh(&format!("_lx{j}")))
                .collect();
            let ly: Vec<String> = (0..c.arg_tys.len())
                .map(|j| self.fresh.fresh(&format!("_ly{j}")))
                .collect();
            let mut cmp = bool_lit(true);
            for ((aty, fx), fy) in c.arg_tys.iter().zip(&lx).zip(&ly).rev() {
                let eq_e = if let Some(d) = self.derived_field_dict(aty, iface_q, &di.params, dicts)
                    && let Some((mval, _)) = self.method_value(iface_q, 0, &d)
                {
                    call_closure(mval, vec![var(fx), var(fy)])
                } else if *aty == Ty::con("String") {
                    prim(PrimOp::StrEq, vec![var(fx), var(fy)])
                } else {
                    prim(PrimOp::Eq, vec![var(fx), var(fy)])
                };
                cmp = if matches!(cmp, FrontendExpr::BoolLit(true)) {
                    eq_e
                } else {
                    if_else(eq_e, cmp, bool_lit(false))
                };
            }
            let y_case = case_expr(
                var(y),
                vec![FrontendAlt {
                    tag: c.tag,
                    ctor_name: c.sym.clone(),
                    bindings: ly,
                    body: cmp,
                }],
                Some(bool_lit(false)),
            );
            x_alts.push(FrontendAlt {
                tag: c.tag,
                ctor_name: c.sym.clone(),
                bindings: lx,
                body: y_case,
            });
        }
        case_expr(var(x), x_alts, None)
    }

    fn derived_ord_body(
        &mut self,
        di: &DataInfo,
        iface_q: &str,
        x: &str,
        y: &str,
        dicts: &[String],
    ) -> FrontendExpr {
        let lt_tag = self.ctors.get_or_register("LT", 0);
        let eq_tag = self.ctors.get_or_register("EQ", 0);
        let gt_tag = self.ctors.get_or_register("GT", 0);
        if self.is_nat(di) {
            return if_else(
                prim(PrimOp::Lt, vec![var(x), var(y)]),
                make_con(lt_tag, "LT", vec![]),
                if_else(
                    prim(PrimOp::Eq, vec![var(x), var(y)]),
                    make_con(eq_tag, "EQ", vec![]),
                    make_con(gt_tag, "GT", vec![]),
                ),
            );
        }
        if is_unit(di) {
            return make_con(eq_tag, "EQ", vec![]);
        }
        let mut x_alts = Vec::with_capacity(di.ctors.len());
        for (ci, cx) in di.ctors.iter().enumerate() {
            let lx: Vec<String> = (0..cx.arg_tys.len())
                .map(|j| self.fresh.fresh(&format!("_lx{j}")))
                .collect();
            let mut y_alts = Vec::with_capacity(di.ctors.len());
            for (cj, cy) in di.ctors.iter().enumerate() {
                let ly: Vec<String> = (0..cy.arg_tys.len())
                    .map(|j| self.fresh.fresh(&format!("_ly{j}")))
                    .collect();
                let arm_body = if ci < cj {
                    make_con(lt_tag, "LT", Vec::new())
                } else if ci > cj {
                    make_con(gt_tag, "GT", Vec::new())
                } else {
                    let mut body = make_con(eq_tag, "EQ", Vec::new());
                    for ((aty, fx), fy) in cx.arg_tys.iter().zip(&lx).zip(&ly).rev() {
                        let cmp_e = if let Some(d) =
                            self.derived_field_dict(aty, iface_q, &di.params, dicts)
                            && let Some((mval, _)) = self.method_value(iface_q, 0, &d)
                        {
                            call_closure(mval, vec![var(fx), var(fy)])
                        } else {
                            if_else(
                                prim(PrimOp::Lt, vec![var(fx), var(fy)]),
                                make_con(lt_tag, "LT", Vec::new()),
                                if_else(
                                    prim(PrimOp::Eq, vec![var(fx), var(fy)]),
                                    make_con(eq_tag, "EQ", Vec::new()),
                                    make_con(gt_tag, "GT", Vec::new()),
                                ),
                            )
                        };
                        if matches!(
                            body,
                            FrontendExpr::MakeCon { ref ctor_name, .. } if ctor_name == "EQ"
                        ) {
                            body = cmp_e;
                        } else {
                            let cv = self.fresh.fresh("_oc");
                            body = let_in(
                                &cv,
                                cmp_e,
                                case_expr(
                                    var(&cv),
                                    vec![FrontendAlt {
                                        tag: eq_tag,
                                        ctor_name: "EQ".to_owned(),
                                        bindings: Vec::new(),
                                        body,
                                    }],
                                    Some(var(&cv)),
                                ),
                            );
                        }
                    }
                    body
                };
                y_alts.push(FrontendAlt {
                    tag: cy.tag,
                    ctor_name: cy.sym.clone(),
                    bindings: ly,
                    body: arm_body,
                });
            }
            x_alts.push(FrontendAlt {
                tag: cx.tag,
                ctor_name: cx.sym.clone(),
                bindings: lx,
                body: case_expr(var(y), y_alts, None),
            });
        }
        case_expr(var(x), x_alts, None)
    }

    fn derived_show_body(
        &mut self,
        di: &DataInfo,
        iface_q: &str,
        prec: &str,
        x: &str,
        dicts: &[String],
    ) -> FrontendExpr {
        if di.ctors.is_empty() {
            return str_lit("");
        }
        if self.is_nat(di) {
            return prim(PrimOp::IntToStr, vec![var(x)]);
        }
        let param_show = |ctx: &mut Self, i: usize| {
            ctx.method_value(iface_q, 0, &Dict::Param(i))
                .map_or_else(unit, |(v, _)| v)
        };
        match (di.name.as_str(), dicts.len()) {
            ("List", 1) if di.ctors.iter().any(|c| c.sym == "Cons") => {
                let elem = param_show(self, 0);
                return self.show_list(x, elem);
            }
            ("Pair", 2) if di.ctors.iter().any(|c| c.sym == "_Tuple2") => {
                let (first, second) = (param_show(self, 0), param_show(self, 1));
                return self.show_pair(x, first, second);
            }
            _ if is_unit(di) => return str_lit("()"),
            _ => {}
        }
        let app_tag = self.ctors.get_or_register("App", 0);
        let mut alts = Vec::with_capacity(di.ctors.len());
        for c in &di.ctors {
            let binds: Vec<String> = (0..c.arg_tys.len())
                .map(|j| self.fresh.fresh(&format!("_sx{j}")))
                .collect();
            let body = if binds.is_empty() {
                str_lit(&c.name)
            } else {
                let mut parts: Vec<FrontendExpr> = vec![str_lit(&c.name)];
                for (aty, fv) in c.arg_tys.iter().zip(&binds) {
                    parts.push(str_lit(" "));
                    let sh = if let Some(d) =
                        self.derived_field_dict(aty, iface_q, &di.params, dicts)
                        && let Some((mval, _)) = self.method_value(iface_q, 1, &d)
                    {
                        call_closure(mval, vec![make_con(app_tag, "App", Vec::new()), var(fv)])
                    } else if *aty == Ty::con("String") {
                        var(fv)
                    } else {
                        prim(PrimOp::IntToStr, vec![var(fv)])
                    };
                    parts.push(sh);
                }
                let text = parts
                    .into_iter()
                    .reduce(|a, b| prim(PrimOp::Append, vec![a, b]))
                    .unwrap_or_else(|| str_lit(&c.name));
                self.show_parens(prec, text)
            };
            alts.push(FrontendAlt {
                tag: c.tag,
                ctor_name: c.sym.clone(),
                bindings: binds,
                body,
            });
        }
        case_expr(var(x), alts, None)
    }

    /// Register the constructors of records and interface dictionaries (pass 1).
    pub(super) fn register_record_and_iface(&mut self, ns: &ModulePath, td: &CstNode) {
        if let Some(rd) = td.child_rule("RecordDecl")
            && has_record_body(rd)
            && let Some(name) = rd
                .child_rule("RecordBody")
                .and_then(|b| b.child_rule("DataTypeName"))
                .map(clean_idr_name)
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
    pub(super) fn masked_call_io(
        &mut self,
        sym: &str,
        args: Vec<FrontendExpr>,
        total: usize,
        mask: &[bool],
        returns_io: bool,
        mode: IoMode,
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
            if returns_io && rest.is_empty() {
                return match mode {
                    IoMode::Run => app(sym.to_owned(), kept),
                    IoMode::Make => self.wrap_io_call(sym, kept),
                };
            }
            let call = app(sym.to_owned(), kept);
            let expr = if rest.is_empty() {
                call
            } else {
                call_closure(call, rest)
            };
            return if mode == IoMode::Run {
                self.run_action(expr)
            } else {
                expr
            };
        }
        let pap = self.fresh.fresh(&format!("_pap_{sym}"));
        let sup: Vec<String> = args.iter().map(|_| self.fresh.fresh("_ps")).collect();
        let rem: Vec<String> = (args.len()..total)
            .map(|_| self.fresh.fresh("_pa"))
            .collect();
        let all: Vec<&String> = sup.iter().chain(rem.iter()).collect();
        let call_args: Vec<FrontendExpr> = all
            .iter()
            .enumerate()
            .filter(|(i, _)| !erased(*i))
            .map(|(_, v)| var(*v))
            .collect();
        let mut params = sup.clone();
        params.extend(rem);
        let pap_body = if returns_io {
            let io = self.fresh.fresh("_io");
            let scope: BTreeSet<String> = params.iter().cloned().collect();
            self.lift_closure(vec![io], app(sym.to_owned(), call_args), &scope)
        } else {
            app(sym.to_owned(), call_args)
        };
        self.funcs
            .push(simple_fn(pap.clone(), false, params, pap_body));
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
