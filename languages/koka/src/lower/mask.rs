//! Dynamic handler masking for `mask<exn>{ ... }` (ADR 0451) and single-effect ordinary
//! `mask<E>{ ... }` (ADR 0414).
//!
//! For each masked effect `E`, active handler activations register unique integer markers (`>= 1`)
//! on an internal `TailResumptive` active stack, and `mask<E>{ block }` pushes the innermost
//! currently unmasked marker onto an internal masked stack for the dynamic extent of `block`.
//! Ordinary effects route `Perform` through PR #315's keyed effect dispatch (`FromValue` integer
//! markers), and `exn` wraps masked raises in `@MaskedExn(masked, exn)` so only unmasked `exn`
//! handlers catch them while `finally` and `@Unwind` pass them through untouched.

use super::*;
use mimoid::frontend_ir::{
    EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr, FrontendCtor, FrontendValType, LiteralKind,
};
use mimoid_lang_common::early_return::children_mut;

pub(super) const EXN_EFFECT_ID: &str = "std__core__exn__exn";
pub(super) const EXN_THROW_SENTINEL: &str = "%koka_exn_throw";
pub(super) const EXN_CATCH_MARK: &str = "%koka_exn_catch";

const EFF_OF_OP_PREFIX: &str = "%eff:";
const EFFECT_DECL_PREFIX: &str = "%effect:";
const EFF_ACTIVE_PREFIX: &str = "%mask_active:";
const EFF_MASKED_PREFIX: &str = "%mask_masked:";
const EFF_SHALLOW_CUTOFF_PREFIX: &str = "%mask_shallow_cutoff:";
const EFF_SHALLOW_OVERRIDE_PREFIX: &str = "%mask_shallow_override:";
const FIRST_UNMASKED_FN: &str = "__koka_mask_first_unmasked";
const CONTAINS_FN: &str = "__koka_mask_contains";
const MARKER_LABEL: &str = "std__core__hnd__marker";

pub(super) fn eff_of_op_key(op_label: &str) -> String {
    format!("{EFF_OF_OP_PREFIX}{op_label}")
}

pub(super) fn effect_decl_key(name: &str) -> String {
    format!("{EFFECT_DECL_PREFIX}{name}")
}

pub(super) fn eff_active_op(eff_id: &str) -> String {
    format!("{EFF_ACTIVE_PREFIX}{eff_id}")
}

pub(super) fn eff_masked_op(eff_id: &str) -> String {
    format!("{EFF_MASKED_PREFIX}{eff_id}")
}

pub(super) fn eff_shallow_cutoff_op(eff_id: &str) -> String {
    format!("{EFF_SHALLOW_CUTOFF_PREFIX}{eff_id}")
}

pub(super) fn eff_shallow_override_op(eff_id: &str) -> String {
    format!("{EFF_SHALLOW_OVERRIDE_PREFIX}{eff_id}")
}

fn mask_nil_ctor() -> (String, u32) {
    ctor_symbol(&ModulePath::from_dotted("std/core/hnd"), "@MaskNil")
}

fn mask_cons_ctor() -> (String, u32) {
    ctor_symbol(&ModulePath::from_dotted("std/core/hnd"), "@MaskCons")
}

fn masked_exn_ctor() -> (String, u32) {
    ctor_symbol(&ModulePath::from_dotted("std/core/exn"), "@MaskedExn")
}

fn mask_nil() -> FrontendExpr {
    let (sym, tag) = mask_nil_ctor();
    make_con(tag, sym, Vec::new())
}

fn mask_cons(head: FrontendExpr, tail: FrontendExpr) -> FrontendExpr {
    let (sym, tag) = mask_cons_ctor();
    make_con(tag, sym, vec![head, tail])
}

fn marker_key_expr(eff_id: &str, value: FrontendExpr) -> EffectKeyExpr<FrontendExpr> {
    EffectKeyExpr {
        effect: eff_id.to_owned(),
        args: vec![EffectKeyArgExpr::FromValue {
            value: Box::new(value),
            kind: LiteralKind::Int,
        }],
    }
}

/// Extract the effect name declared by an `EffectDecl` node.
pub(super) fn effect_decl_name(ed: &CstNode) -> Option<String> {
    let eb = ed.child_rule("EffectBody")?;
    eb.child_rule("TypeId")
        .or_else(|| {
            eb.child_rule("OpDecl")
                .and_then(|od| od.child_rule("Identifier"))
        })
        .map(|n| n.collect_text().trim().to_owned())
}

/// Record `op_label -> eff_sym` for every `EffectDecl` in `root`.
pub(super) fn collect_effect_ops(
    root: &CstNode,
    module: &ModulePath,
    out: &mut BTreeMap<String, String>,
) {
    for td in top_decls(root) {
        let Some(ed) = td.child_rule("EffectDecl") else {
            continue;
        };
        let Some(eff_name) = effect_decl_name(ed) else {
            continue;
        };
        let eff_sym = qualified_symbol(module, &eff_name);
        for od in ed.find_all("OpDecl") {
            if let Some(id) = od.child_rule("Identifier") {
                let op_label = qualified_symbol(module, id.collect_text().trim());
                out.insert(op_label, eff_sym.clone());
            }
        }
    }
}

/// Lower `mask<eff_id>(action)` by masking the innermost unmasked registration for `eff_id`.
pub(super) fn mask_block(fresh: &mut Fresh, eff_id: &str, action: FrontendExpr) -> FrontendExpr {
    let act = fresh.fresh("_mask_act");
    let active = fresh.fresh("_mask_active");
    let masked = fresh.fresh("_mask_masked");
    let skip = fresh.fresh("_mask_skip");
    let run_plain = call_clo(var(&act), Vec::new());
    let run_masked = handle_expr(
        call_clo(var(&act), Vec::new()),
        vec![FrontendHandler {
            op: eff_masked_op(eff_id),
            effect_match: None,
            params: Vec::new(),
            kind: HandlerKind::TailResumptive,
            body: resume_expr(mask_cons(var(&skip), var(&masked))),
        }],
        None,
    );
    let body = if_else(
        prim(PrimOp::Eq, vec![var(&skip), int(0)]),
        run_plain,
        run_masked,
    );
    let body = let_in(
        &skip,
        app(FIRST_UNMASKED_FN, vec![var(&active), var(&masked)]),
        body,
    );
    let body = let_in(
        &masked,
        perform(None, eff_masked_op(eff_id), Vec::new()),
        body,
    );
    let body = let_in(
        &active,
        perform(None, eff_active_op(eff_id), Vec::new()),
        body,
    );
    let_in(&act, action, body)
}

/// Collect all effect ids masked anywhere in `funcs`.
pub(super) fn collect_masked_effects<'a>(
    funcs: impl IntoIterator<Item = &'a FrontendFunc>,
) -> BTreeSet<String> {
    fn walk(e: &FrontendExpr, out: &mut BTreeSet<String>) {
        if let FrontendExpr::Perform { op, .. } = e {
            if let Some(eff) = op.strip_prefix(EFF_ACTIVE_PREFIX) {
                out.insert(eff.to_owned());
            } else if let Some(eff) = op.strip_prefix(EFF_MASKED_PREFIX) {
                out.insert(eff.to_owned());
            }
        }
        for c in mimoid_lang_common::early_return::children(e) {
            walk(c, out);
        }
    }
    let mut out = BTreeSet::new();
    for f in funcs {
        walk(&f.body, &mut out);
    }
    out
}

/// Strip `exn` mask sentinels when no `mask<exn>` is present in the program.
pub(super) fn strip_exn_mask_sentinels(expr: &mut FrontendExpr) {
    for c in children_mut(expr) {
        strip_exn_mask_sentinels(c);
    }
    match expr {
        FrontendExpr::App { func, args, .. } if func == EXN_THROW_SENTINEL && args.len() == 1 => {
            *expr = std::mem::replace(&mut args[0], unit());
        }
        FrontendExpr::Let { name, body, .. } if name == EXN_CATCH_MARK => {
            *expr = std::mem::replace(body.as_mut(), unit());
        }
        _ => {}
    }
}

/// Rewrite `exn` throws and handlers to honor dynamic `mask<exn>` exclusion (ADR 0451).
pub(super) fn apply_exn_mask(expr: &mut FrontendExpr, fresh: &mut Fresh) {
    for c in children_mut(expr) {
        apply_exn_mask(c, fresh);
    }
    match expr {
        FrontendExpr::App { func, args, .. } if func == EXN_THROW_SENTINEL && args.len() == 1 => {
            let ex = std::mem::replace(&mut args[0], unit());
            let ev = fresh.fresh("_exn_val");
            let ms = fresh.fresh("_exn_ms");
            let h = fresh.fresh("_exn_h");
            let t = fresh.fresh("_exn_t");
            let (nil_sym, nil_tag) = mask_nil_ctor();
            let (cons_sym, cons_tag) = mask_cons_ctor();
            let (m_sym, m_tag) = masked_exn_ctor();
            let checked = case_expr(
                var(&ms),
                vec![
                    FrontendAlt {
                        tag: nil_tag,
                        ctor_name: nil_sym,
                        bindings: Vec::new(),
                        body: var(&ev),
                    },
                    FrontendAlt {
                        tag: cons_tag,
                        ctor_name: cons_sym,
                        bindings: vec![h, t],
                        body: make_con(m_tag, m_sym, vec![var(&ms), var(&ev)]),
                    },
                ],
                None,
            );
            let body = let_in(
                &ms,
                perform(None, eff_masked_op(EXN_EFFECT_ID), Vec::new()),
                checked,
            );
            *expr = let_in(&ev, ex, body);
        }
        FrontendExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let is_exn_catch = matches!(
                handler.as_ref(),
                FrontendExpr::Let { name, .. } if name == EXN_CATCH_MARK
            );
            if !is_exn_catch {
                return;
            }
            let inner_clause = match handler.as_mut() {
                FrontendExpr::Let { body, .. } => std::mem::replace(body.as_mut(), unit()),
                _ => unreachable!(),
            };
            let orig_body = std::mem::replace(body.as_mut(), unit());
            let exn_m = fresh.fresh("_exn_m");
            let outer = fresh.fresh("_exn_outer");
            let ms = fresh.fresh("_exn_ms");
            let inner = fresh.fresh("_exn_inner");
            let (m_sym, m_tag) = masked_exn_ctor();
            let wrapped_body = handle_expr(
                orig_body,
                vec![FrontendHandler {
                    op: eff_active_op(EXN_EFFECT_ID),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(mask_cons(var(&exn_m), var(&outer))),
                }],
                None,
            );
            let unwrapped_branch = let_in(catch_var.clone(), var(&inner), inner_clause.clone());
            let masked_branch = if_else(
                app(CONTAINS_FN, vec![var(&ms), var(&exn_m)]),
                throw_expr(var(catch_var.as_str())),
                unwrapped_branch,
            );
            let new_handler = case_expr(
                var(catch_var.as_str()),
                vec![FrontendAlt {
                    tag: m_tag,
                    ctor_name: m_sym,
                    bindings: vec![ms, inner],
                    body: masked_branch,
                }],
                Some(inner_clause),
            );
            let tc = try_catch(wrapped_body, catch_var.clone(), new_handler);
            let with_outer = let_in(
                &outer,
                perform(None, eff_active_op(EXN_EFFECT_ID), Vec::new()),
                tc,
            );
            *expr = let_in(&exn_m, perform(None, MARKER_LABEL, Vec::new()), with_outer);
        }
        _ => {}
    }
}

/// Rewrite ordinary `Handle` and `Perform` nodes for effects in `user_masked` (ADR 0414).
/// Records `(shallow_closure_func, eff_id)` pairs for `CaptureCont` handlers so
/// `rcontext.resume-shallow` retargets captured marker lookups to the resuming handler.
pub(super) fn apply_effect_mask(
    expr: &mut FrontendExpr,
    op_to_eff: &BTreeMap<String, String>,
    user_masked: &BTreeSet<String>,
    fresh: &mut Fresh,
    shallow_patches: &mut Vec<(String, String)>,
) {
    for c in children_mut(expr) {
        apply_effect_mask(c, op_to_eff, user_masked, fresh, shallow_patches);
    }
    match expr {
        FrontendExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } if effect_key.is_none() => {
            let Some(eff_id) = op_to_eff.get(op).filter(|id| user_masked.contains(*id)) else {
                return;
            };
            let active = fresh.fresh("_eff_active");
            let masked = fresh.fresh("_eff_masked");
            let target = fresh.fresh("_eff_target");
            let perf = FrontendExpr::Perform {
                eff: eff.clone().or_else(|| Some(eff_id.clone())),
                op: op.clone(),
                effect_key: Some(marker_key_expr(eff_id, var(&target))),
                args: std::mem::take(args),
            };
            let body = let_in(
                &target,
                app(FIRST_UNMASKED_FN, vec![var(&active), var(&masked)]),
                perf,
            );
            let body = let_in(
                &masked,
                perform(None, eff_masked_op(eff_id), Vec::new()),
                body,
            );
            *expr = let_in(
                &active,
                perform(None, eff_active_op(eff_id), Vec::new()),
                body,
            );
        }
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut matched_effs: Vec<String> = Vec::new();
            for h in handlers.iter() {
                if h.effect_match.is_none()
                    && let Some(eff_id) =
                        op_to_eff.get(&h.op).filter(|id| user_masked.contains(*id))
                    && !matched_effs.contains(eff_id)
                {
                    matched_effs.push(eff_id.clone());
                }
            }
            if matched_effs.is_empty() {
                return;
            }
            let mut markers: BTreeMap<String, (String, String)> = BTreeMap::new();
            for eff_id in &matched_effs {
                markers.insert(
                    eff_id.clone(),
                    (fresh.fresh("_eff_m"), fresh.fresh("_eff_outer")),
                );
            }
            for h in handlers.iter_mut() {
                if h.effect_match.is_none()
                    && let Some(eff_id) = op_to_eff.get(&h.op)
                    && let Some((m, _)) = markers.get(eff_id)
                {
                    h.effect_match =
                        Some(EffectKeyMatchExpr::Exact(marker_key_expr(eff_id, var(m))));
                    if h.kind == HandlerKind::CaptureCont {
                        attach_shallow_marker(&mut h.body, eff_id, m, shallow_patches);
                    }
                }
            }
            let mut inner_body = std::mem::replace(body.as_mut(), unit());
            for eff_id in matched_effs.iter().rev() {
                let (m, outer) = &markers[eff_id];
                let c_cell = fresh.fresh("_eff_c_cell");
                let o_cell = fresh.fresh("_eff_o_cell");
                let active_body = let_in(
                    &c_cell,
                    perform(None, eff_shallow_cutoff_op(eff_id), Vec::new()),
                    let_in(
                        &o_cell,
                        perform(None, eff_shallow_override_op(eff_id), Vec::new()),
                        if_else(
                            prim(
                                PrimOp::Le,
                                vec![var(m), prim(PrimOp::RefGet, vec![var(&c_cell)])],
                            ),
                            prim(PrimOp::RefGet, vec![var(&o_cell)]),
                            mask_cons(var(m), var(outer)),
                        ),
                    ),
                );
                inner_body = handle_expr(
                    inner_body,
                    vec![FrontendHandler {
                        op: eff_active_op(eff_id),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: resume_expr(active_body),
                    }],
                    None,
                );
            }
            let mut wrapped = FrontendExpr::Handle {
                body: Box::new(inner_body),
                handlers: std::mem::take(handlers),
                ret: ret.take(),
            };
            for eff_id in matched_effs.iter().rev() {
                let (m, outer) = &markers[eff_id];
                wrapped = let_in(
                    outer,
                    perform(None, eff_active_op(eff_id), Vec::new()),
                    wrapped,
                );
                wrapped = let_in(m, perform(None, MARKER_LABEL, Vec::new()), wrapped);
            }
            *expr = wrapped;
        }
        _ => {}
    }
}

/// Register the internal constructors used by masking on `module`.
pub(super) fn register_ctors(module: &mut FrontendCoreModule, exn_masked: bool) {
    let push_ctor = |module: &mut FrontendCoreModule, (name, tag): (String, u32), arity: usize| {
        if module.ctors.iter().any(|c| c.name == name) {
            return;
        }
        module.ctors.push(FrontendCtor {
            name,
            tag,
            arity,
            field_names: (0..arity).map(|i| format!("f{i}")).collect(),
            field_types: vec![FrontendValType::Unknown; arity],
        });
    };
    push_ctor(module, mask_nil_ctor(), 0);
    push_ctor(module, mask_cons_ctor(), 2);
    if exn_masked {
        push_ctor(module, masked_exn_ctor(), 2);
    }
}

/// Build the helper functions `__koka_mask_contains` and `__koka_mask_first_unmasked`.
pub(super) fn helper_funcs() -> Vec<FrontendFunc> {
    let (nil_sym, nil_tag) = mask_nil_ctor();
    let (cons_sym, cons_tag) = mask_cons_ctor();

    // contains(list, target) -> bool
    let contains_body = case_expr(
        var("_list"),
        vec![
            FrontendAlt {
                tag: nil_tag,
                ctor_name: nil_sym.clone(),
                bindings: Vec::new(),
                body: bool_lit(false),
            },
            FrontendAlt {
                tag: cons_tag,
                ctor_name: cons_sym.clone(),
                bindings: vec!["_h".to_owned(), "_t".to_owned()],
                body: if_else(
                    prim(PrimOp::Eq, vec![var("_h"), var("_target")]),
                    bool_lit(true),
                    app(CONTAINS_FN, vec![var("_t"), var("_target")]),
                ),
            },
        ],
        None,
    );
    let contains = simple_fn(
        CONTAINS_FN,
        false,
        vec!["_list".to_owned(), "_target".to_owned()],
        contains_body,
    );

    // first_unmasked(active, masked) -> int (0 when none)
    let first_body = case_expr(
        var("_active"),
        vec![
            FrontendAlt {
                tag: nil_tag,
                ctor_name: nil_sym,
                bindings: Vec::new(),
                body: int(0),
            },
            FrontendAlt {
                tag: cons_tag,
                ctor_name: cons_sym,
                bindings: vec!["_m".to_owned(), "_rest".to_owned()],
                body: if_else(
                    app(CONTAINS_FN, vec![var("_masked"), var("_m")]),
                    app(FIRST_UNMASKED_FN, vec![var("_rest"), var("_masked")]),
                    var("_m"),
                ),
            },
        ],
        None,
    );
    let first = simple_fn(
        FIRST_UNMASKED_FN,
        false,
        vec!["_active".to_owned(), "_masked".to_owned()],
        first_body,
    );

    vec![contains, first]
}

fn attach_shallow_marker(
    expr: &mut FrontendExpr,
    eff_id: &str,
    marker: &str,
    shallow_patches: &mut Vec<(String, String)>,
) {
    if let FrontendExpr::MakeCon {
        ctor_name, fields, ..
    } = expr
        && (ctor_name.ends_with("@ResumeContext") || ctor_name.ends_with("_atResumeContext"))
        && fields.len() == 3
        && let FrontendExpr::Closure { func, captures } = &mut fields[1]
    {
        captures.push(var(marker));
        shallow_patches.push((func.clone(), eff_id.to_owned()));
        return;
    }
    for c in children_mut(expr) {
        attach_shallow_marker(c, eff_id, marker, shallow_patches);
    }
}

fn wrap_raw_ctx_shallow_call(
    expr: &mut FrontendExpr,
    eff_id: &str,
    m_param: &str,
    fresh: &mut Fresh,
) -> bool {
    if let FrontendExpr::Case { alts, .. } = expr
        && let Some(alt) = alts.iter_mut().find(|a| a.ctor_name == "__EffRawCtx")
    {
        let orig = std::mem::replace(&mut alt.body, unit());
        let cur = fresh.fresh("_sh_cur");
        let c_cell = fresh.fresh("_sh_c_cell");
        let o_cell = fresh.fresh("_sh_o_cell");
        let prev_c = fresh.fresh("_sh_prev_c");
        let prev_o = fresh.fresh("_sh_prev_o");
        let next_c = fresh.fresh("_sh_next_c");
        let res = fresh.fresh("_sh_res");
        let ex = fresh.fresh("_sh_ex");
        let s1 = fresh.fresh("_sh_s1");
        let s2 = fresh.fresh("_sh_s2");
        let restore = |body: FrontendExpr, s1: &str, s2: &str| {
            let_in(
                s1,
                prim(PrimOp::RefSet, vec![var(&c_cell), var(&prev_c)]),
                let_in(
                    s2,
                    prim(PrimOp::RefSet, vec![var(&o_cell), var(&prev_o)]),
                    body,
                ),
            )
        };
        let ok_body = let_in(&res, orig, restore(var(&res), &s1, &s2));
        let err_s1 = fresh.fresh("_sh_es1");
        let err_s2 = fresh.fresh("_sh_es2");
        let err_body = restore(throw_expr(var(&ex)), &err_s1, &err_s2);
        let guarded = try_catch(ok_body, &ex, err_body);
        let s3 = fresh.fresh("_sh_s3");
        let s4 = fresh.fresh("_sh_s4");
        let set_cells = let_in(
            &next_c,
            if_else(
                prim(PrimOp::Gt, vec![var(m_param), var(&prev_c)]),
                var(m_param),
                var(&prev_c),
            ),
            let_in(
                &s3,
                prim(PrimOp::RefSet, vec![var(&c_cell), var(&next_c)]),
                let_in(
                    &s4,
                    prim(PrimOp::RefSet, vec![var(&o_cell), var(&cur)]),
                    guarded,
                ),
            ),
        );
        alt.body = let_in(
            &cur,
            perform(None, eff_active_op(eff_id), Vec::new()),
            let_in(
                &c_cell,
                perform(None, eff_shallow_cutoff_op(eff_id), Vec::new()),
                let_in(
                    &o_cell,
                    perform(None, eff_shallow_override_op(eff_id), Vec::new()),
                    let_in(
                        &prev_c,
                        prim(PrimOp::RefGet, vec![var(&c_cell)]),
                        let_in(&prev_o, prim(PrimOp::RefGet, vec![var(&o_cell)]), set_cells),
                    ),
                ),
            ),
        );
        return true;
    }
    for c in children_mut(expr) {
        if wrap_raw_ctx_shallow_call(c, eff_id, m_param, fresh) {
            return true;
        }
    }
    false
}

/// Patch lifted `rcontext.resume-shallow` closures for masked effects so resumed continuations
/// route their captured marker lookups to the resuming handler (ADR 0414 + ADR 0464).
pub(super) fn patch_shallow_resumes(func: &mut FrontendFunc, eff_id: &str, fresh: &mut Fresh) {
    let m_param = fresh.fresh("_shallow_m");
    let insert_at = func.params.len().saturating_sub(1);
    func.params.insert(insert_at, m_param.clone());
    if !func.param_types.is_empty() {
        func.param_types.insert(
            insert_at.min(func.param_types.len()),
            FrontendValType::Unknown,
        );
    }
    wrap_raw_ctx_shallow_call(&mut func.body, eff_id, &m_param, fresh);
}

/// Wrap `body` with root `ACTIVE`, `MASKED`, and shallow-override handlers for all masked effects.
pub(super) fn wrap_entry_masks(
    mut body: FrontendExpr,
    masked_effects: &BTreeSet<String>,
) -> FrontendExpr {
    for (idx, eff_id) in masked_effects.iter().rev().enumerate() {
        let c_cell = format!("_mask_shallow_cutoff_cell_{idx}");
        let o_cell = format!("_mask_shallow_override_cell_{idx}");
        body = handle_expr(
            body,
            vec![
                FrontendHandler {
                    op: eff_active_op(eff_id),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(mask_nil()),
                },
                FrontendHandler {
                    op: eff_masked_op(eff_id),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(mask_nil()),
                },
                FrontendHandler {
                    op: eff_shallow_cutoff_op(eff_id),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(var(&c_cell)),
                },
                FrontendHandler {
                    op: eff_shallow_override_op(eff_id),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(var(&o_cell)),
                },
            ],
            None,
        );
        body = let_in(&o_cell, prim(PrimOp::RefNew, vec![mask_nil()]), body);
        body = let_in(&c_cell, prim(PrimOp::RefNew, vec![int(0)]), body);
    }
    body
}

/// Unwrap `@MaskedExn(_, inner)` in `mimoid_entry`'s top-level uncaught exception handler.
pub(super) fn unwrap_masked_exn_in_entry(entry: &mut FrontendFunc) {
    let (m_sym, m_tag) = masked_exn_ctor();
    if let FrontendExpr::TryCatch {
        catch_var, handler, ..
    } = &mut entry.body
    {
        let inner = "_uncaught_inner".to_owned();
        let orig = std::mem::replace(handler.as_mut(), unit());
        let unwrapped = case_expr(
            var(catch_var.as_str()),
            vec![FrontendAlt {
                tag: m_tag,
                ctor_name: m_sym,
                bindings: vec!["_uncaught_ms".to_owned(), inner.clone()],
                body: var(&inner),
            }],
            Some(var(catch_var.as_str())),
        );
        **handler = let_in(catch_var.clone(), unwrapped, orig);
    }
}
