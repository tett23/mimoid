//! Shared pattern compilation, free-variable analysis, and Pratt/infix helpers
//! used across the 6 language frontends in `languages/`.

use crate::exact;
use crate::ir::{
    Fresh, app, bool_lit, case_expr, closure, float_lit, if_else, int, join_expr, jump_expr,
    let_in, prim, simple_fn, str_lit, str_of_bytes, unsupported, var,
};
use crate::lazy_value::{force, force_keeping_errors};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc, PrimOp};
use std::collections::{BTreeMap, BTreeSet};

fn collect_effect_arg_free_vars(
    arg: &mimoid::frontend_ir::EffectKeyArgExpr<FrontendExpr>,
    bound: &BTreeSet<String>,
    resolve: &dyn Fn(&str) -> Option<Vec<String>>,
    out: &mut BTreeSet<String>,
) {
    use mimoid::frontend_ir::EffectKeyArgExpr;
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for child in args {
                collect_effect_arg_free_vars(child, bound, resolve, out);
            }
        }
        EffectKeyArgExpr::FromValue { value, .. } | EffectKeyArgExpr::RuntimeWitness(value) => {
            collect_free_vars_with(value, bound, resolve, out);
        }
        EffectKeyArgExpr::Literal(_) | EffectKeyArgExpr::EvidenceParam(_) => {}
    }
}

/// Collect free variables of `expr` excluding names in `bound`.
pub fn collect_free_vars(
    expr: &FrontendExpr,
    bound: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    collect_free_vars_with(expr, bound, &|_| None, out);
}

/// The captures of each function of a group of local functions that may call one another.
///
/// Before the captures are known, each call of the function `i` passes the single variable
/// `markers[i]`, so `free[i]`, the free variables of its body, also names the functions it calls
/// (directly, or through the closures inside it). The captures of a function are its own free
/// variables and those of every function it can reach.
#[must_use]
pub fn resolve_group_captures(markers: &[String], free: &[BTreeSet<String>]) -> Vec<Vec<String>> {
    let mut caps = free.to_vec();
    loop {
        let mut changed = false;
        for i in 0..caps.len() {
            for (j, marker) in markers.iter().enumerate() {
                if i != j && caps[i].contains(marker) {
                    let reached = caps[j].clone();
                    let before = caps[i].len();
                    caps[i].extend(reached);
                    changed |= caps[i].len() != before;
                }
            }
        }
        if !changed {
            break;
        }
    }
    caps.into_iter()
        .map(|vars| vars.into_iter().filter(|v| !markers.contains(v)).collect())
        .collect()
}

/// `collect_free_vars` for an expression in which some variables stand for others:
/// `resolve` gives the variables that such a variable stands for.
pub fn collect_free_vars_with(
    expr: &FrontendExpr,
    bound: &BTreeSet<String>,
    resolve: &dyn Fn(&str) -> Option<Vec<String>>,
    out: &mut BTreeSet<String>,
) {
    match expr {
        FrontendExpr::Var(v) => {
            let vars = resolve(v).unwrap_or_else(|| vec![v.clone()]);
            out.extend(vars.into_iter().filter(|v| !bound.contains(v)));
        }
        FrontendExpr::IntLit(_)
        | FrontendExpr::BoolLit(_)
        | FrontendExpr::StrLit(_)
        | FrontendExpr::HostOpaqueLit { .. }
        | FrontendExpr::BigIntLit { .. }
        | FrontendExpr::FloatLit(_)
        | FrontendExpr::UnitLit
        | FrontendExpr::Erased => {}
        FrontendExpr::MakeEffectWitness { arg } => {
            collect_effect_arg_free_vars(arg, bound, resolve, out);
        }
        FrontendExpr::Let {
            name, value, body, ..
        }
        | FrontendExpr::LetThunk {
            name, value, body, ..
        } => {
            collect_free_vars_with(value, bound, resolve, out);
            let mut b2 = bound.clone();
            b2.insert(name.clone());
            collect_free_vars_with(body, &b2, resolve, out);
        }
        FrontendExpr::LetRec { bindings, body } => {
            let mut b2 = bound.clone();
            for b in bindings {
                b2.insert(b.name.clone());
            }
            for b in bindings {
                collect_free_vars_with(&b.value, &b2, resolve, out);
            }
            collect_free_vars_with(body, &b2, resolve, out);
        }
        FrontendExpr::Force(e)
        | FrontendExpr::Resume(e)
        | FrontendExpr::Throw(e)
        | FrontendExpr::Assume { body: e, .. } => collect_free_vars_with(e, bound, resolve, out),
        FrontendExpr::Join {
            params, body, cont, ..
        } => {
            collect_free_vars_with(cont, bound, resolve, out);
            let mut b2 = bound.clone();
            for p in params {
                b2.insert(p.clone());
            }
            collect_free_vars_with(body, &b2, resolve, out);
        }
        FrontendExpr::Jump { args, .. }
        | FrontendExpr::Prim { args, .. }
        | FrontendExpr::MakeCon { fields: args, .. }
        | FrontendExpr::App { args, .. }
        | FrontendExpr::BuiltinCall { args, .. }
        | FrontendExpr::HostCall { args, .. } => {
            for a in args {
                collect_free_vars_with(a, bound, resolve, out);
            }
        }
        FrontendExpr::Perform {
            args, effect_key, ..
        } => {
            for arg in args {
                collect_free_vars_with(arg, bound, resolve, out);
            }
            if let Some(key) = effect_key {
                for arg in &key.args {
                    collect_effect_arg_free_vars(arg, bound, resolve, out);
                }
            }
        }
        FrontendExpr::Closure { captures, .. } => {
            for c in captures {
                collect_free_vars_with(c, bound, resolve, out);
            }
        }
        FrontendExpr::CallClosure { closure, args, .. } => {
            collect_free_vars_with(closure, bound, resolve, out);
            for a in args {
                collect_free_vars_with(a, bound, resolve, out);
            }
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_free_vars_with(cond, bound, resolve, out);
            collect_free_vars_with(then_br, bound, resolve, out);
            collect_free_vars_with(else_br, bound, resolve, out);
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_free_vars_with(scrutinee, bound, resolve, out);
            for alt in alts {
                let mut b2 = bound.clone();
                for bd in &alt.bindings {
                    b2.insert(bd.clone());
                }
                collect_free_vars_with(&alt.body, &b2, resolve, out);
            }
            if let Some(d) = default {
                collect_free_vars_with(d, bound, resolve, out);
            }
        }
        FrontendExpr::While { cond, body } => {
            collect_free_vars_with(cond, bound, resolve, out);
            collect_free_vars_with(body, bound, resolve, out);
        }
        FrontendExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            collect_free_vars_with(body, bound, resolve, out);
            let mut b2 = bound.clone();
            b2.insert(catch_var.clone());
            collect_free_vars_with(handler, &b2, resolve, out);
        }
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_free_vars_with(body, bound, resolve, out);
            for h in handlers {
                if let Some(mimoid::frontend_ir::EffectKeyMatchExpr::Exact(key)) = &h.effect_match {
                    for arg in &key.args {
                        collect_effect_arg_free_vars(arg, bound, resolve, out);
                    }
                }
                let mut b2 = bound.clone();
                for p in &h.params {
                    b2.insert(p.clone());
                }
                collect_free_vars_with(&h.body, &b2, resolve, out);
            }
            if let Some((rp, rb)) = ret {
                let mut b2 = bound.clone();
                b2.insert(rp.clone());
                collect_free_vars_with(rb, &b2, resolve, out);
            }
        }
        FrontendExpr::RecordMake { fields, .. } => {
            for (_, v) in fields {
                collect_free_vars_with(v, bound, resolve, out);
            }
        }
        FrontendExpr::RecordGet { record, .. } => {
            collect_free_vars_with(record, bound, resolve, out);
        }
        FrontendExpr::RecordSet { record, value, .. } => {
            collect_free_vars_with(record, bound, resolve, out);
            collect_free_vars_with(value, bound, resolve, out);
        }
    }
}

/// Lift an inline lambda into `funcs` capturing free variables from `outer_scope` (ordered deterministically).
pub fn lift_lambda_with_caps(
    prefix: &str,
    params: Vec<String>,
    body: FrontendExpr,
    outer_scope: &BTreeSet<String>,
    fresh: &mut Fresh,
    funcs: &mut Vec<FrontendFunc>,
    arities: &mut BTreeMap<String, usize>,
) -> FrontendExpr {
    let mut param_set: BTreeSet<String> = params.iter().cloned().collect();
    let _ = &mut param_set;
    let mut fv = BTreeSet::new();
    collect_free_vars(&body, &param_set, &mut fv);
    let caps: Vec<String> = fv.intersection(outer_scope).cloned().collect();
    let lam_name = fresh.fresh(prefix);
    let mut full_params = caps.clone();
    full_params.extend(params);
    arities.insert(lam_name.clone(), full_params.len());
    funcs.push(simple_fn(&lam_name, false, full_params, body));
    closure(lam_name, caps.into_iter().map(var).collect())
}

/// Generic nested pattern tree compiled into `Join`/`Jump`/`Case`/`If` chains.
#[derive(Debug, Clone)]
pub enum Pat {
    Wild,
    Var(String),
    Int(i64),
    BigInt {
        neg: bool,
        words: Vec<u64>,
    },
    Bool(bool),
    /// A floating-point number, equal to the value as `FEq` compares.
    Float(f64),
    Str(String),
    /// A string whose bytes are not UTF-8.
    Bytes(Vec<u8>),
    /// An array with one element for each pattern.
    Array(Vec<Pat>),
    /// A pattern of an embedded library that the frontend cannot lower. The program writes the
    /// text and stops where it tries the pattern (ADR 0307).
    Unsupported(String),
    Con {
        ctor: String,
        tag: u32,
        args: Vec<Pat>,
    },
    /// A natural number above zero, whose predecessor matches the pattern.
    Succ(Box<Pat>),
    As(String, Box<Pat>),
    Or(Box<Pat>, Box<Pat>),
    /// A value that both patterns match.
    And(Box<Pat>, Box<Pat>),
    /// The integers from the first to the second, both included.
    IntRange(i64, i64),
    /// The value that a mutable cell holds when the pattern is matched.
    Ref(Box<Pat>),
    /// The value of a lazy value, which is computed when the pattern is matched (ADR 0298).
    Lazy(Box<Pat>),
    /// The value of a lazy value that `lazy_value::delay` made.
    Delay(Box<Pat>),
    /// Fields of a record whose type only its tag tells.
    Fields(Vec<FieldPat>),
    /// The pattern, for a value that the function with this name gives `true` for.
    Test(String, Box<Pat>),
}

/// A pattern for one field of a record: `alts` holds the field in each type the record may have.
#[derive(Debug, Clone)]
pub struct FieldPat {
    pub alts: Vec<FieldRef>,
    /// A value of no tag in `alts` is a cell, and the field is what it holds.
    pub cell: bool,
    pub pat: Pat,
}

/// A field of a record type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRef {
    pub ctor: String,
    pub tag: u32,
    pub arity: usize,
    pub index: usize,
    /// The field holds a cell.
    pub mutable: bool,
}

/// Read a field of the record `record`, whose type its tag tells among `alts`.
pub fn read_field(record: &str, alts: &[FieldRef], cell: bool, fresh: &mut Fresh) -> FrontendExpr {
    let alts = alts
        .iter()
        .map(|f| {
            let bindings: Vec<String> = (0..f.arity).map(|_| fresh.fresh("_rf")).collect();
            let value = var(&bindings[f.index]);
            FrontendAlt {
                tag: f.tag,
                ctor_name: f.ctor.clone(),
                body: if f.mutable {
                    prim(PrimOp::RefGet, vec![value])
                } else {
                    value
                },
                bindings,
            }
        })
        .collect();
    let default = cell.then(|| prim(PrimOp::RefGet, vec![var(record)]));
    case_expr(var(record), alts, default)
}

/// A compiled pattern arm: `(pattern, optional_guard_builder, body_builder)` where
/// the closures receive `(env_with_pattern_bindings, scope_with_pattern_bindings, fresh)`.
#[allow(clippy::type_complexity)]
pub type PatArm<'a> = (
    Pat,
    Option<
        Box<
            dyn FnOnce(&BTreeMap<String, String>, &BTreeSet<String>, &mut Fresh) -> FrontendExpr
                + 'a,
        >,
    >,
    Box<dyn FnOnce(&BTreeMap<String, String>, &BTreeSet<String>, &mut Fresh) -> FrontendExpr + 'a>,
);

/// Compile sequential pattern match arms over variable `sv` with nested constructors, literals,
/// guards, `As` bindings, and `Or` patterns using `Join` failure continuations. `on_fail` runs
/// when no arm matches.
pub fn compile_pat_arms_or<'a>(
    sv: &str,
    mut arms: Vec<PatArm<'a>>,
    on_fail: FrontendExpr,
    env: &BTreeMap<String, String>,
    scope: &BTreeSet<String>,
    fresh: &mut Fresh,
) -> FrontendExpr {
    if arms.is_empty() {
        return on_fail;
    }
    let (pat, guard_opt, body_fn) = arms.remove(0);

    // Unconditional wild/var with no guard needs no Join wrapper.
    if guard_opt.is_none() {
        match &pat {
            Pat::Wild => return body_fn(env, scope, fresh),
            Pat::Var(raw) => {
                let vn = fresh.fresh("_pv");
                let mut e2 = env.clone();
                e2.insert(raw.clone(), vn.clone());
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                return let_in(vn, var(sv), body_fn(&e2, &s2, fresh));
            }
            _ => {}
        }
    }

    let fail_j = fresh.fresh("_mfj");
    let fail_j_c = fail_j.clone();
    let fail_body = compile_pat_arms_or(sv, arms, on_fail, env, scope, fresh);
    let on_fail = jump_expr(&fail_j, Vec::new());

    let check = compile_single_pat(
        sv,
        &pat,
        env,
        scope,
        fresh,
        &on_fail,
        Box::new(move |e2, s2, fr| {
            let b_expr = body_fn(&e2, &s2, fr);
            if let Some(g_fn) = guard_opt {
                let g_expr = g_fn(&e2, &s2, fr);
                if_else(g_expr, b_expr, jump_expr(&fail_j_c, Vec::new()))
            } else {
                b_expr
            }
        }),
    );

    join_expr(&fail_j, Vec::new(), fail_body, check)
}

#[allow(clippy::type_complexity)]
fn compile_single_pat<'a>(
    sv: &str,
    pat: &Pat,
    env: &BTreeMap<String, String>,
    scope: &BTreeSet<String>,
    fresh: &mut Fresh,
    on_fail: &FrontendExpr,
    cont: Box<
        dyn FnOnce(BTreeMap<String, String>, BTreeSet<String>, &mut Fresh) -> FrontendExpr + 'a,
    >,
) -> FrontendExpr {
    match pat {
        Pat::Wild => cont(env.clone(), scope.clone(), fresh),
        Pat::Var(raw) => {
            let vn = fresh.fresh("_pv");
            let mut e2 = env.clone();
            e2.insert(raw.clone(), vn.clone());
            let mut s2 = scope.clone();
            s2.insert(vn.clone());
            let_in(vn, var(sv), cont(e2, s2, fresh))
        }
        Pat::As(raw, inner) => {
            let vn = fresh.fresh("_as");
            let mut e2 = env.clone();
            e2.insert(raw.clone(), vn.clone());
            let mut s2 = scope.clone();
            s2.insert(vn.clone());
            let inner_expr = compile_single_pat(sv, inner, &e2, &s2, fresh, on_fail, cont);
            let_in(vn, var(sv), inner_expr)
        }
        Pat::Int(n) => if_else(
            prim(PrimOp::Eq, vec![var(sv), int(*n)]),
            cont(env.clone(), scope.clone(), fresh),
            on_fail.clone(),
        ),
        Pat::IntRange(first, last) => if_else(
            if_else(
                prim(PrimOp::Ge, vec![var(sv), int(*first)]),
                prim(PrimOp::Le, vec![var(sv), int(*last)]),
                bool_lit(false),
            ),
            cont(env.clone(), scope.clone(), fresh),
            on_fail.clone(),
        ),
        Pat::BigInt { neg, words } => if_else(
            prim(
                PrimOp::Eq,
                vec![
                    var(sv),
                    FrontendExpr::BigIntLit {
                        neg: *neg,
                        words: words.clone(),
                    },
                ],
            ),
            cont(env.clone(), scope.clone(), fresh),
            on_fail.clone(),
        ),
        Pat::Succ(inner) => {
            let pred = fresh.fresh("_pred");
            let matched = compile_single_pat(&pred, inner, env, scope, fresh, on_fail, cont);
            if_else(
                exact::ex(PrimOp::Gt, var(sv), exact::lit(0)),
                let_in(
                    &pred,
                    exact::ex(PrimOp::Sub, var(sv), exact::lit(1)),
                    matched,
                ),
                on_fail.clone(),
            )
        }
        Pat::Bool(b) => if_else(
            prim(PrimOp::Eq, vec![var(sv), bool_lit(*b)]),
            cont(env.clone(), scope.clone(), fresh),
            on_fail.clone(),
        ),
        Pat::Float(v) => if_else(
            prim(PrimOp::FEq, vec![var(sv), float_lit(*v)]),
            cont(env.clone(), scope.clone(), fresh),
            on_fail.clone(),
        ),
        Pat::Str(s) => if_else(
            prim(PrimOp::StrEq, vec![var(sv), str_lit(s.clone())]),
            cont(env.clone(), scope.clone(), fresh),
            on_fail.clone(),
        ),
        Pat::Unsupported(text) => unsupported(fresh, text),
        Pat::Bytes(bytes) => {
            let text = str_of_bytes(bytes.clone(), fresh);
            if_else(
                prim(PrimOp::StrEq, vec![var(sv), text]),
                cont(env.clone(), scope.clone(), fresh),
                on_fail.clone(),
            )
        }
        Pat::Array(items) => {
            let binds: Vec<String> = items.iter().map(|_| fresh.fresh("_item")).collect();
            let mut s2 = scope.clone();
            s2.extend(binds.iter().cloned());
            let body = chain_field_pats(&binds, items, env, &s2, fresh, on_fail, cont);
            let body = binds
                .into_iter()
                .enumerate()
                .rev()
                .fold(body, |body, (i, item)| {
                    let index = int(i as i64);
                    let_in(item, prim(PrimOp::ArrayGet, vec![var(sv), index]), body)
                });
            let length = prim(PrimOp::ArrayLen, vec![var(sv)]);
            if_else(
                prim(PrimOp::Eq, vec![length, int(items.len() as i64)]),
                body,
                on_fail.clone(),
            )
        }
        Pat::And(p1, p2) => {
            let values = [sv.to_owned(), sv.to_owned()];
            let pats = [(**p1).clone(), (**p2).clone()];
            chain_field_pats(&values, &pats, env, scope, fresh, on_fail, cont)
        }
        Pat::Test(test, inner) => if_else(
            app(test, vec![var(sv)]),
            compile_single_pat(sv, inner, env, scope, fresh, on_fail, cont),
            on_fail.clone(),
        ),
        Pat::Ref(inner) => {
            let v = fresh.fresh("_rv");
            let mut s2 = scope.clone();
            s2.insert(v.clone());
            let body = compile_single_pat(&v, inner, env, &s2, fresh, on_fail, cont);
            let_in(v, prim(PrimOp::RefGet, vec![var(sv)]), body)
        }
        Pat::Lazy(inner) => {
            let v = fresh.fresh("_rv");
            let mut s2 = scope.clone();
            s2.insert(v.clone());
            let value = force_keeping_errors(fresh, var(sv));
            let body = compile_single_pat(&v, inner, env, &s2, fresh, on_fail, cont);
            let_in(v, value, body)
        }
        Pat::Delay(inner) => {
            let v = fresh.fresh("_rv");
            let mut s2 = scope.clone();
            s2.insert(v.clone());
            let value = force(fresh, var(sv));
            let body = compile_single_pat(&v, inner, env, &s2, fresh, on_fail, cont);
            let_in(v, value, body)
        }
        Pat::Fields(fields) => {
            let binds: Vec<String> = fields.iter().map(|_| fresh.fresh("_fv")).collect();
            let reads: Vec<FrontendExpr> = fields
                .iter()
                .map(|f| read_field(sv, &f.alts, f.cell, fresh))
                .collect();
            let pats: Vec<Pat> = fields.iter().map(|f| f.pat.clone()).collect();
            let mut s2 = scope.clone();
            s2.extend(binds.iter().cloned());
            let body = chain_field_pats(&binds, &pats, env, &s2, fresh, on_fail, cont);
            binds
                .into_iter()
                .zip(reads)
                .rev()
                .fold(body, |body, (b, read)| let_in(b, read, body))
        }
        Pat::Con { ctor, tag, args } => {
            let mut binds = Vec::with_capacity(args.len());
            for _ in args {
                binds.push(fresh.fresh("_f"));
            }
            let alt_body = chain_field_pats(&binds, args, env, scope, fresh, on_fail, cont);
            case_expr(
                var(sv),
                vec![FrontendAlt {
                    tag: *tag,
                    ctor_name: ctor.clone(),
                    bindings: binds,
                    body: alt_body,
                }],
                Some(on_fail.clone()),
            )
        }
        Pat::Or(p1, p2) => {
            let mid_j = fresh.fresh("_orj");
            let e_c = env.clone();
            let s_c = scope.clone();
            let mut names = Vec::new();
            collect_pat_names(p1, &mut names);
            if names.is_empty() {
                let mid1 = mid_j.clone();
                let p2_expr = compile_single_pat(
                    sv,
                    p2,
                    &e_c,
                    &s_c,
                    fresh,
                    on_fail,
                    Box::new(move |_, _, _| jump_expr(&mid1, Vec::new())),
                );
                let mid2 = mid_j.clone();
                let p1_expr = compile_single_pat(
                    sv,
                    p1,
                    env,
                    scope,
                    fresh,
                    &p2_expr,
                    Box::new(move |_, _, _| jump_expr(&mid2, Vec::new())),
                );
                join_expr(
                    &mid_j,
                    Vec::new(),
                    cont(env.clone(), scope.clone(), fresh),
                    p1_expr,
                )
            } else {
                let j_params: Vec<String> = names.iter().map(|_| fresh.fresh("_oj")).collect();
                let mut e_join = env.clone();
                let mut s_join = scope.clone();
                for (raw, jp) in names.iter().zip(j_params.iter()) {
                    e_join.insert(raw.clone(), jp.clone());
                    s_join.insert(jp.clone());
                }
                let mid_clone = mid_j.clone();
                let names_1 = names.clone();
                let p2_expr = compile_single_pat(
                    sv,
                    p2,
                    env,
                    scope,
                    fresh,
                    on_fail,
                    Box::new(move |e2, _, _| {
                        let args = names_1
                            .iter()
                            .map(|n| var(e2.get(n).cloned().unwrap_or_default()))
                            .collect();
                        jump_expr(&mid_clone, args)
                    }),
                );
                let mid_clone2 = mid_j.clone();
                let names_2 = names.clone();
                let p1_expr = compile_single_pat(
                    sv,
                    p1,
                    env,
                    scope,
                    fresh,
                    &p2_expr,
                    Box::new(move |e1, _, _| {
                        let args = names_2
                            .iter()
                            .map(|n| var(e1.get(n).cloned().unwrap_or_default()))
                            .collect();
                        jump_expr(&mid_clone2, args)
                    }),
                );
                join_expr(&mid_j, j_params, cont(e_join, s_join, fresh), p1_expr)
            }
        }
    }
}

fn collect_pat_names(pat: &Pat, out: &mut Vec<String>) {
    match pat {
        Pat::Var(n) => {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
        Pat::As(n, inner) => {
            if !out.contains(n) {
                out.push(n.clone());
            }
            collect_pat_names(inner, out);
        }
        Pat::Con { args, .. } | Pat::Array(args) => {
            for a in args {
                collect_pat_names(a, out);
            }
        }
        Pat::And(a, b) => {
            collect_pat_names(a, out);
            collect_pat_names(b, out);
        }
        Pat::Or(a, _) | Pat::Succ(a) => collect_pat_names(a, out),
        Pat::Ref(a) | Pat::Lazy(a) | Pat::Delay(a) | Pat::Test(_, a) => collect_pat_names(a, out),
        Pat::Fields(fields) => fields.iter().for_each(|f| collect_pat_names(&f.pat, out)),
        Pat::Wild
        | Pat::Int(_)
        | Pat::IntRange(..)
        | Pat::BigInt { .. }
        | Pat::Bool(_)
        | Pat::Float(_)
        | Pat::Str(_)
        | Pat::Bytes(_)
        | Pat::Unsupported(_) => {}
    }
}

#[allow(clippy::type_complexity)]
fn chain_field_pats<'a>(
    binds: &[String],
    pats: &[Pat],
    env: &BTreeMap<String, String>,
    scope: &BTreeSet<String>,
    fresh: &mut Fresh,
    on_fail: &FrontendExpr,
    cont: Box<
        dyn FnOnce(BTreeMap<String, String>, BTreeSet<String>, &mut Fresh) -> FrontendExpr + 'a,
    >,
) -> FrontendExpr {
    if binds.is_empty() {
        return cont(env.clone(), scope.clone(), fresh);
    }
    let fvar = binds[0].clone();
    let fpat = pats[0].clone();
    let rest_b = binds[1..].to_vec();
    let rest_p = pats[1..].to_vec();
    let on_fail_c = on_fail.clone();
    let mut s_next = scope.clone();
    s_next.insert(fvar.clone());

    compile_single_pat(
        &fvar,
        &fpat,
        env,
        &s_next,
        fresh,
        on_fail,
        Box::new(move |e2, s2, fr| {
            chain_field_pats(&rest_b, &rest_p, &e2, &s2, fr, &on_fail_c, cont)
        }),
    )
}

/// Precedence-climbing helper for folding flat `(operand, (op, operand)*)` infix chains.
/// `spec` returns `(precedence, is_right_assoc)` for an operator token.
pub fn fold_infix<E>(
    first: E,
    rest: &[(String, E)],
    min_prec: u8,
    pos: &mut usize,
    spec: &dyn Fn(&str) -> (u8, bool),
    combine: &mut dyn FnMut(E, &str, E) -> E,
) -> E
where
    E: Clone,
{
    let mut lhs = first;
    while *pos < rest.len() {
        let (ref op, ref rhs_atom) = rest[*pos];
        let (prec, right_assoc) = spec(op);
        if prec < min_prec {
            break;
        }
        *pos += 1;
        let next_min = if right_assoc { prec } else { prec + 1 };
        let rhs = fold_infix(rhs_atom.clone(), rest, next_min, pos, spec, combine);
        lhs = combine(lhs, op, rhs);
    }
    lhs
}

#[cfg(test)]
mod effect_key_tests {
    use super::*;
    use mimoid::frontend_ir::{
        EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr, FrontendHandler, HandlerKind,
        LiteralKind,
    };

    #[test]
    fn effect_key_value_refs_are_free_variables() {
        let key = EffectKeyExpr {
            effect: "Tagged".to_owned(),
            args: vec![EffectKeyArgExpr::FromValue {
                value: Box::new(FrontendExpr::Var("tag".to_owned())),
                kind: LiteralKind::String,
            }],
        };
        let expr = FrontendExpr::Handle {
            body: Box::new(FrontendExpr::Perform {
                eff: Some("Tagged".to_owned()),
                op: "ask".to_owned(),
                effect_key: Some(key.clone()),
                args: Vec::new(),
            }),
            handlers: vec![FrontendHandler {
                op: "ask".to_owned(),
                effect_match: Some(EffectKeyMatchExpr::Exact(key)),
                params: Vec::new(),
                kind: HandlerKind::TailResumptive,
                body: FrontendExpr::UnitLit,
            }],
            ret: None,
        };
        let mut free = BTreeSet::new();
        collect_free_vars(&expr, &BTreeSet::new(), &mut free);
        assert_eq!(free, BTreeSet::from(["tag".to_owned()]));
    }
}
