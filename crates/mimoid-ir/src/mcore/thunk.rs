use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demand {
    Absent,
    Lazy,
    Strict,
}

pub(super) enum SinkResult {
    Sunk(CoreExpr),
    Unchanged(CoreExpr, CoreExpr),
}

pub fn sink_conditional_thunks(expr: CoreExpr, stats: &mut OptimizationStats) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => match sink_single_thunk(name, cycle_mode, *value, *body, stats) {
            SinkResult::Sunk(sunk) => sunk,
            SinkResult::Unchanged(value, body) => CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: Box::new(value),
                body: Box::new(body),
            },
        },
        other => other,
    })
}

pub(super) fn sink_single_thunk(
    name: SymId,
    cycle_mode: CycleMode,
    value: CoreExpr,
    body: CoreExpr,
    stats: &mut OptimizationStats,
) -> SinkResult {
    let mut fv = BTreeSet::new();
    collect_free_vars(&value, &mut fv);
    if fv.contains(&name) || infer_expr_purity(&value) > Purity::PartialPure {
        return SinkResult::Unchanged(value, body);
    }
    sink_single_thunk_inner(name, cycle_mode, value, body, &fv, stats)
}

pub(super) fn sink_single_thunk_inner(
    name: SymId,
    cycle_mode: CycleMode,
    value: CoreExpr,
    body: CoreExpr,
    fv: &BTreeSet<SymId>,
    stats: &mut OptimizationStats,
) -> SinkResult {
    match body {
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let in_c = occurs_in_expr(name, &cond);
            let in_t = occurs_in_expr(name, &then_br);
            let in_e = occurs_in_expr(name, &else_br);
            if !in_c && in_t && !in_e {
                stats.thunks_sunk += 1;
                let new_then =
                    match sink_single_thunk_inner(name, cycle_mode, value, *then_br, fv, stats) {
                        SinkResult::Sunk(sunk) => sunk,
                        SinkResult::Unchanged(value, then_br) => CoreExpr::LetThunk {
                            name,
                            cycle_mode,
                            value: Box::new(value),
                            body: Box::new(then_br),
                        },
                    };
                return SinkResult::Sunk(CoreExpr::If {
                    cond,
                    then_br: Box::new(new_then),
                    else_br,
                });
            }
            if !in_c && !in_t && in_e {
                stats.thunks_sunk += 1;
                let new_else =
                    match sink_single_thunk_inner(name, cycle_mode, value, *else_br, fv, stats) {
                        SinkResult::Sunk(sunk) => sunk,
                        SinkResult::Unchanged(value, else_br) => CoreExpr::LetThunk {
                            name,
                            cycle_mode,
                            value: Box::new(value),
                            body: Box::new(else_br),
                        },
                    };
                return SinkResult::Sunk(CoreExpr::If {
                    cond,
                    then_br,
                    else_br: Box::new(new_else),
                });
            }
            if !in_c && !in_t && !in_e {
                return SinkResult::Sunk(CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                });
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                },
            )
        }
        CoreExpr::Case {
            scrutinee,
            mut alts,
            mut default,
        } => {
            if !occurs_in_expr(name, &scrutinee) {
                let alt_uses: Vec<bool> = alts
                    .iter()
                    .map(|a| !a.bindings.contains(&name) && occurs_in_expr(name, &a.body))
                    .collect();
                let def_uses = default.as_deref().is_some_and(|d| occurs_in_expr(name, d));
                let use_count = alt_uses.iter().filter(|&&u| u).count() + usize::from(def_uses);
                if use_count == 0 {
                    return SinkResult::Sunk(CoreExpr::Case {
                        scrutinee,
                        alts,
                        default,
                    });
                }
                if use_count == 1 {
                    if def_uses {
                        if let Some(d) = default.take() {
                            stats.thunks_sunk += 1;
                            let new_d = match sink_single_thunk_inner(
                                name, cycle_mode, value, *d, fv, stats,
                            ) {
                                SinkResult::Sunk(sunk) => sunk,
                                SinkResult::Unchanged(value, d) => CoreExpr::LetThunk {
                                    name,
                                    cycle_mode,
                                    value: Box::new(value),
                                    body: Box::new(d),
                                },
                            };
                            return SinkResult::Sunk(CoreExpr::Case {
                                scrutinee,
                                alts,
                                default: Some(Box::new(new_d)),
                            });
                        }
                    } else if let Some(idx) = alt_uses.iter().position(|&u| u) {
                        let conflicts = alts[idx]
                            .bindings
                            .iter()
                            .any(|b| *b == name || fv.contains(b));
                        if !conflicts {
                            stats.thunks_sunk += 1;
                            let old_body =
                                std::mem::replace(&mut alts[idx].body, CoreExpr::UnitLit);
                            let new_body = match sink_single_thunk_inner(
                                name, cycle_mode, value, old_body, fv, stats,
                            ) {
                                SinkResult::Sunk(sunk) => sunk,
                                SinkResult::Unchanged(value, old_body) => CoreExpr::LetThunk {
                                    name,
                                    cycle_mode,
                                    value: Box::new(value),
                                    body: Box::new(old_body),
                                },
                            };
                            alts[idx].body = new_body;
                            return SinkResult::Sunk(CoreExpr::Case {
                                scrutinee,
                                alts,
                                default,
                            });
                        }
                    }
                }
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::Case {
                    scrutinee,
                    alts,
                    default,
                },
            )
        }
        CoreExpr::Let {
            name: b,
            value: bv,
            body: inner,
            purity,
        } => {
            if b != name
                && purity <= Purity::PartialPure
                && !occurs_in_expr(name, &bv)
                && !fv.contains(&b)
            {
                return match sink_single_thunk_inner(name, cycle_mode, value, *inner, fv, stats) {
                    SinkResult::Sunk(new_inner) => SinkResult::Sunk(CoreExpr::Let {
                        name: b,
                        value: bv,
                        body: Box::new(new_inner),
                        purity,
                    }),
                    SinkResult::Unchanged(value, orig_inner) => SinkResult::Unchanged(
                        value,
                        CoreExpr::Let {
                            name: b,
                            value: bv,
                            body: Box::new(orig_inner),
                            purity,
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::Let {
                    name: b,
                    value: bv,
                    body: inner,
                    purity,
                },
            )
        }
        CoreExpr::LetThunk {
            name: b,
            cycle_mode: b_mode,
            value: bv,
            body: inner,
        } => {
            if b != name
                && infer_expr_purity(&bv) <= Purity::PartialPure
                && !occurs_in_expr(name, &bv)
                && !fv.contains(&b)
            {
                return match sink_single_thunk_inner(name, cycle_mode, value, *inner, fv, stats) {
                    SinkResult::Sunk(new_inner) => SinkResult::Sunk(CoreExpr::LetThunk {
                        name: b,
                        cycle_mode: b_mode,
                        value: bv,
                        body: Box::new(new_inner),
                    }),
                    SinkResult::Unchanged(value, orig_inner) => SinkResult::Unchanged(
                        value,
                        CoreExpr::LetThunk {
                            name: b,
                            cycle_mode: b_mode,
                            value: bv,
                            body: Box::new(orig_inner),
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::LetThunk {
                    name: b,
                    cycle_mode: b_mode,
                    value: bv,
                    body: inner,
                },
            )
        }
        CoreExpr::LetRec {
            bindings,
            body: inner,
        } => {
            let can_cross = !bindings.iter().any(|b| {
                b.name == name
                    || fv.contains(&b.name)
                    || occurs_in_expr(name, &b.value)
                    || infer_expr_purity(&b.value) > Purity::PartialPure
            });
            if can_cross {
                return match sink_single_thunk_inner(name, cycle_mode, value, *inner, fv, stats) {
                    SinkResult::Sunk(new_inner) => SinkResult::Sunk(CoreExpr::LetRec {
                        bindings,
                        body: Box::new(new_inner),
                    }),
                    SinkResult::Unchanged(value, orig_inner) => SinkResult::Unchanged(
                        value,
                        CoreExpr::LetRec {
                            bindings,
                            body: Box::new(orig_inner),
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::LetRec {
                    bindings,
                    body: inner,
                },
            )
        }
        CoreExpr::Join {
            name: jname,
            params,
            body: jbody,
            cont,
        } => {
            if !occurs_in_expr(name, &jbody) {
                return match sink_single_thunk_inner(name, cycle_mode, value, *cont, fv, stats) {
                    SinkResult::Sunk(new_cont) => SinkResult::Sunk(CoreExpr::Join {
                        name: jname,
                        params,
                        body: jbody,
                        cont: Box::new(new_cont),
                    }),
                    SinkResult::Unchanged(value, orig_cont) => SinkResult::Unchanged(
                        value,
                        CoreExpr::Join {
                            name: jname,
                            params,
                            body: jbody,
                            cont: Box::new(orig_cont),
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::Join {
                    name: jname,
                    params,
                    body: jbody,
                    cont,
                },
            )
        }
        other => SinkResult::Unchanged(value, other),
    }
}

pub(super) fn join_branch_demand(a: Demand, b: Demand) -> Demand {
    match (a, b) {
        (Demand::Absent, Demand::Absent) => Demand::Absent,
        (Demand::Strict, Demand::Strict) => Demand::Strict,
        _ => Demand::Lazy,
    }
}

pub(super) fn seq_demand(before: Demand, before_may_effect: bool, after: Demand) -> Demand {
    match (before, after) {
        (Demand::Strict, _) => Demand::Strict,
        (Demand::Lazy, Demand::Strict) if !before_may_effect => Demand::Strict,
        (Demand::Absent, Demand::Strict) if !before_may_effect => Demand::Strict,
        (Demand::Absent, Demand::Absent) => Demand::Absent,
        _ => Demand::Lazy,
    }
}

pub(super) fn prim_arg_is_strict(op: PrimOp, arg_idx: usize) -> bool {
    match op {
        PrimOp::RefNew => false,
        PrimOp::RefSet => arg_idx == 0,
        PrimOp::ArrayNew => arg_idx == 0,
        PrimOp::ArraySet => arg_idx < 2,
        _ => true,
    }
}

pub(super) fn expr_may_effect_or_force(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. }
        | CoreExpr::Closure { .. } => false,
        CoreExpr::Force(_)
        | CoreExpr::HostCall { .. }
        | CoreExpr::Perform { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::TryCatch { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::While { .. }
        | CoreExpr::BuiltinCall { .. }
        | CoreExpr::Resume(_)
        | CoreExpr::Jump { .. }
        | CoreExpr::Join { .. }
        | CoreExpr::CallClosure { .. }
        | CoreExpr::App { .. } => true,
        CoreExpr::Prim { op, args, .. } => {
            matches!(
                op,
                PrimOp::Div
                    | PrimOp::Mod
                    | PrimOp::UDiv
                    | PrimOp::UMod
                    | PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::RefSet
                    | PrimOp::ArrayNew
                    | PrimOp::ArrayGet
                    | PrimOp::ArraySet
                    | PrimOp::ArrayUnshare
                    | PrimOp::BytesNew
                    | PrimOp::BytesGet
                    | PrimOp::BytesSet
                    | PrimOp::BytesCopy
                    | PrimOp::BytesGetU32
                    | PrimOp::BytesSetU32
                    | PrimOp::BytesFill
                    | PrimOp::ExactNew
                    | PrimOp::ExactSetWord
                    | PrimOp::ExactFinish
                    | PrimOp::ExactToStr
                    | PrimOp::ExactFailed
            ) || args.iter().any(expr_may_effect_or_force)
        }
        CoreExpr::MakeCon { fields, .. } => fields.iter().any(expr_may_effect_or_force),
        CoreExpr::Let { value, body, .. } => {
            expr_may_effect_or_force(value) || expr_may_effect_or_force(body)
        }
        CoreExpr::LetThunk { body, .. } | CoreExpr::LetRec { body, .. } => {
            expr_may_effect_or_force(body)
        }
        CoreExpr::Assume { body, .. } | CoreExpr::RecordGet { record: body, .. } => {
            expr_may_effect_or_force(body)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_may_effect_or_force(cond)
                || expr_may_effect_or_force(then_br)
                || expr_may_effect_or_force(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_may_effect_or_force(scrutinee)
                || alts.iter().any(|a| expr_may_effect_or_force(&a.body))
                || default.as_deref().is_some_and(expr_may_effect_or_force)
        }
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| expr_may_effect_or_force(v)),
        CoreExpr::RecordSet { record, value, .. } => {
            expr_may_effect_or_force(record) || expr_may_effect_or_force(value)
        }
    }
}

pub(super) fn is_terminating_small_pure(expr: &CoreExpr, raw: &RawInts) -> bool {
    !expr_may_effect_or_force(expr)
        && infer_expr_purity_with_raw(expr, raw) == Purity::TotalPure
        && expr_node_count(expr) <= 8
}

pub(super) fn demand_of_var(
    target: SymId,
    expr: &CoreExpr,
    syms: &SymTable,
    strict_params: &SymMap<BitSet>,
) -> Demand {
    match expr {
        CoreExpr::Var(v) => {
            if *v == target {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => Demand::Absent,
        CoreExpr::Force(inner) => match inner.as_ref() {
            CoreExpr::Var(v) if *v == target => Demand::Strict,
            other => demand_of_var(target, other, syms, strict_params),
        },
        CoreExpr::Prim { op, args, .. } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for (i, a) in args.iter().enumerate() {
                let d = if prim_arg_is_strict(*op, i)
                    && matches!(a, CoreExpr::Var(v) if *v == target)
                {
                    Demand::Strict
                } else {
                    demand_of_var(target, a, syms, strict_params)
                };
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let cond_d = if matches!(cond.as_ref(), CoreExpr::Var(v) if *v == target) {
                Demand::Strict
            } else {
                demand_of_var(target, cond, syms, strict_params)
            };
            if cond_d == Demand::Strict {
                return Demand::Strict;
            }
            let br_d = join_branch_demand(
                demand_of_var(target, then_br, syms, strict_params),
                demand_of_var(target, else_br, syms, strict_params),
            );
            seq_demand(cond_d, expr_may_effect_or_force(cond), br_d)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let scrut_d = if matches!(scrutinee.as_ref(), CoreExpr::Var(v) if *v == target) {
                Demand::Strict
            } else {
                demand_of_var(target, scrutinee, syms, strict_params)
            };
            if scrut_d == Demand::Strict {
                return Demand::Strict;
            }
            let mut br_d: Option<Demand> = None;
            for alt in alts {
                let ad = if alt.bindings.contains(&target) {
                    Demand::Absent
                } else {
                    demand_of_var(target, &alt.body, syms, strict_params)
                };
                br_d = Some(br_d.map_or(ad, |prev| join_branch_demand(prev, ad)));
            }
            if let Some(d) = default {
                let dd = demand_of_var(target, d, syms, strict_params);
                br_d = Some(br_d.map_or(dd, |prev| join_branch_demand(prev, dd)));
            }
            let br_d = br_d.unwrap_or(Demand::Absent);
            seq_demand(scrut_d, expr_may_effect_or_force(scrutinee), br_d)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let val_d = demand_of_var(target, value, syms, strict_params);
            if val_d == Demand::Strict {
                return Demand::Strict;
            }
            let body_d = if *name == target {
                Demand::Absent
            } else {
                demand_of_var(target, body, syms, strict_params)
            };
            seq_demand(val_d, expr_may_effect_or_force(value), body_d)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            let val_d = if occurs_in_expr(target, value) {
                Demand::Lazy
            } else {
                Demand::Absent
            };
            let body_d = if *name == target {
                Demand::Absent
            } else {
                demand_of_var(target, body, syms, strict_params)
            };
            seq_demand(val_d, false, body_d)
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                return Demand::Absent;
            }
            let val_d = if bindings.iter().any(|b| occurs_in_expr(target, &b.value)) {
                Demand::Lazy
            } else {
                Demand::Absent
            };
            let body_d = demand_of_var(target, body, syms, strict_params);
            seq_demand(val_d, false, body_d)
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let cont_d = demand_of_var(target, cont, syms, strict_params);
            let body_used = !params.contains(&target) && occurs_in_expr(target, body);
            if cont_d == Demand::Strict && !body_used {
                Demand::Strict
            } else if cont_d != Demand::Absent || body_used {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::Jump { args, .. } => {
            if args.iter().any(|a| occurs_in_expr(target, a)) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::App { func, args, .. } => {
            let mask = strict_params.get(syms.resolve(*func));
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for (i, a) in args.iter().enumerate() {
                let d = if mask.is_some_and(|m| m.contains(i))
                    && matches!(a, CoreExpr::Var(v) if *v == target)
                {
                    Demand::Strict
                } else {
                    demand_of_var(target, a, syms, strict_params)
                };
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut acc = demand_of_var(target, closure, syms, strict_params);
            let mut seen_eff = expr_may_effect_or_force(closure);
            for a in args {
                let d = demand_of_var(target, a, syms, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::Closure { captures, .. } => {
            if captures.iter().any(|c| occurs_in_expr(target, c)) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::MakeCon { fields, .. } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for f in fields {
                let d = demand_of_var(target, f, syms, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(f);
            }
            acc
        }
        CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for a in args {
                let d = demand_of_var(target, a, syms, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::Handle { .. }
        | CoreExpr::TryCatch { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::Resume(_) => {
            if occurs_in_expr(target, expr) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::Assume { body, .. } | CoreExpr::RecordGet { record: body, .. } => {
            demand_of_var(target, body, syms, strict_params)
        }
        CoreExpr::While { cond, body } => {
            let cd = demand_of_var(target, cond, syms, strict_params);
            if cd == Demand::Strict {
                Demand::Strict
            } else if cd != Demand::Absent || occurs_in_expr(target, body) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::RecordMake { fields } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for (_, v) in fields {
                let d = demand_of_var(target, v, syms, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(v);
            }
            acc
        }
        CoreExpr::RecordSet { record, value, .. } => {
            let rd = demand_of_var(target, record, syms, strict_params);
            let vd = demand_of_var(target, value, syms, strict_params);
            seq_demand(rd, expr_may_effect_or_force(record), vd)
        }
    }
}

pub(super) fn compute_strict_params(program: &CoreProgram) -> SymMap<BitSet> {
    let mut map: SymMap<BitSet> = SymMap::with_capacity(program.funcs.len());
    for f in &program.funcs {
        if f.purity <= Purity::PartialPure && !f.params.is_empty() {
            map.insert(&f.name, BitSet::with_bits(f.params.len()));
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for f in &program.funcs {
            if f.purity > Purity::PartialPure || f.params.is_empty() {
                continue;
            }
            for (idx, param) in f.params.iter().enumerate() {
                let already = map.get(&f.name).is_some_and(|bs| bs.contains(idx));
                if already {
                    continue;
                }
                let Some(param_sym) = program.syms.get(param) else {
                    continue;
                };
                if demand_of_var(param_sym, &f.body, &program.syms, &map) == Demand::Strict {
                    let bs = map.get_mut(&f.name).expect("inserted above");
                    bs.insert(idx);
                    changed = true;
                }
            }
        }
    }
    map
}

pub fn strictify_thunks(expr: CoreExpr, stats: &mut OptimizationStats) -> CoreExpr {
    let empty_syms = SymTable::new();
    strictify_thunks_with_demand(
        expr,
        &empty_syms,
        &SymMap::new(),
        &RawInts::default(),
        stats,
    )
}

pub(super) fn strictify_thunks_with_demand(
    expr: CoreExpr,
    syms: &SymTable,
    strict_params: &SymMap<BitSet>,
    raw: &RawInts,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::LetThunk {
            name,
            value,
            body,
            cycle_mode,
        } => {
            let mut fv = BTreeSet::new();
            collect_free_vars(&value, &mut fv);
            let val_purity = infer_expr_purity_with_raw(&value, raw);
            let mode_ok = cycle_mode == CycleMode::StrictCycleError || cycle_mode.is_blackhole();
            let demand_strict = demand_of_var(name, &body, syms, strict_params) == Demand::Strict;
            let safe_pure = is_terminating_small_pure(&value, raw);
            if mode_ok
                && !fv.contains(&name)
                && val_purity <= Purity::PartialPure
                && (demand_strict || safe_pure)
            {
                stats.thunks_strictified += 1;
                let unforced_body = unforce_var(name, *body);
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(unforced_body),
                    purity: val_purity,
                }
            } else {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body,
                }
            }
        }
        other => other,
    })
}

pub(super) fn unforce_var(target: SymId, expr: CoreExpr) -> CoreExpr {
    match expr {
        CoreExpr::Force(inner) => {
            let rewritten = unforce_var(target, *inner);
            match rewritten {
                CoreExpr::Var(n) if n == target => rewritten,
                other => CoreExpr::Force(Box::new(other)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = Box::new(unforce_var(target, *value));
            let new_body = if name == target {
                body
            } else {
                Box::new(unforce_var(target, *body))
            };
            CoreExpr::Let {
                name,
                value: new_val,
                body: new_body,
                purity,
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let new_val = Box::new(unforce_var(target, *value));
            let new_body = if name == target {
                body
            } else {
                Box::new(unforce_var(target, *body))
            };
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: new_val,
                body: new_body,
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                CoreExpr::LetRec { bindings, body }
            } else {
                CoreExpr::LetRec {
                    bindings: bindings
                        .into_iter()
                        .map(|b| CoreRecBinding {
                            name: b.name,
                            cycle_mode: b.cycle_mode,
                            value: unforce_var(target, b.value),
                        })
                        .collect(),
                    body: Box::new(unforce_var(target, *body)),
                }
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let new_body = if params.contains(&target) {
                body
            } else {
                Box::new(unforce_var(target, *body))
            };
            let new_cont = Box::new(unforce_var(target, *cont));
            CoreExpr::Join {
                name,
                params,
                body: new_body,
                cont: new_cont,
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_scrut = Box::new(unforce_var(target, *scrutinee));
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let body = if a.bindings.contains(&target) {
                        a.body
                    } else {
                        unforce_var(target, a.body)
                    };
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body,
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(unforce_var(target, *d)));
            CoreExpr::Case {
                scrutinee: new_scrut,
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let new_body = Box::new(unforce_var(target, *body));
            let new_handlers = handlers
                .into_iter()
                .map(|h| {
                    let body = if h.params.contains(&target) {
                        h.body
                    } else {
                        unforce_var(target, h.body)
                    };
                    CoreHandler {
                        op: h.op,
                        effect_match: h.effect_match.clone(),
                        params: h.params,
                        kind: h.kind,
                        body,
                    }
                })
                .collect();
            let new_ret = ret.map(|(v, b)| {
                let nb = if v == target {
                    b
                } else {
                    Box::new(unforce_var(target, *b))
                };
                (v, nb)
            });
            CoreExpr::Handle {
                body: new_body,
                handlers: new_handlers,
                ret: new_ret,
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = Box::new(unforce_var(target, *body));
            let new_handler = if catch_var == target {
                handler
            } else {
                Box::new(unforce_var(target, *handler))
            };
            CoreExpr::TryCatch {
                body: new_body,
                catch_var,
                handler: new_handler,
            }
        }
        other => map_expr_children(other, &mut |child| unforce_var(target, child)),
    }
}

#[derive(Clone)]
pub(super) enum CyclicClosureShape {
    Closure {
        func: SymId,
        captures: Vec<CoreExpr>,
    },
    NewtypeClosure {
        tag: u32,
        ctor_name: SymId,
        func: SymId,
        captures: Vec<CoreExpr>,
    },
}

pub(super) fn unwrap_trivial_core_expr(mut expr: &CoreExpr) -> &CoreExpr {
    loop {
        match expr {
            CoreExpr::Force(inner) | CoreExpr::Assume { body: inner, .. } => expr = inner,
            CoreExpr::Let {
                name, value, body, ..
            } if matches!(body.as_ref(), CoreExpr::Var(v) if v == name) => {
                let mut fv = BTreeSet::new();
                collect_free_vars(value, &mut fv);
                if !fv.contains(name) {
                    expr = value;
                } else {
                    return expr;
                }
            }
            CoreExpr::LetRec { bindings, body }
                if bindings.len() == 1
                    && matches!(body.as_ref(), CoreExpr::Var(v) if v == &bindings[0].name) =>
            {
                let mut fv = BTreeSet::new();
                collect_free_vars(&bindings[0].value, &mut fv);
                if !fv.contains(&bindings[0].name) {
                    expr = &bindings[0].value;
                } else {
                    return expr;
                }
            }
            _ => return expr,
        }
    }
}

pub(super) fn unwrap_forced_var(expr: &CoreExpr) -> Option<(SymId, bool)> {
    match expr {
        CoreExpr::Var(v) => Some((*v, false)),
        CoreExpr::Force(inner) => match unwrap_trivial_core_expr(inner) {
            CoreExpr::Var(v) => Some((*v, true)),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn extract_cyclic_closure_shape(expr: &CoreExpr) -> Option<CyclicClosureShape> {
    match unwrap_trivial_core_expr(expr) {
        CoreExpr::Closure { func, captures } => Some(CyclicClosureShape::Closure {
            func: *func,
            captures: captures.clone(),
        }),
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } if fields.len() == 1 => match unwrap_trivial_core_expr(&fields[0]) {
            CoreExpr::Closure { func, captures } => Some(CyclicClosureShape::NewtypeClosure {
                tag: *tag,
                ctor_name: *ctor_name,
                func: *func,
                captures: captures.clone(),
            }),
            _ => None,
        },
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let CoreExpr::Closure { func, captures } = unwrap_trivial_core_expr(value) else {
                return None;
            };
            let CoreExpr::MakeCon {
                tag,
                ctor_name,
                fields,
            } = unwrap_trivial_core_expr(body)
            else {
                return None;
            };
            if fields.len() == 1
                && matches!(unwrap_trivial_core_expr(&fields[0]), CoreExpr::Var(v) if v == name)
            {
                Some(CyclicClosureShape::NewtypeClosure {
                    tag: *tag,
                    ctor_name: *ctor_name,
                    func: *func,
                    captures: captures.clone(),
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn shift_param_index_set(
    set: &BTreeSet<usize>,
    orig_cap_count: usize,
    new_cap_count: usize,
) -> BTreeSet<usize> {
    set.iter()
        .filter(|&&i| i >= orig_cap_count)
        .map(|&i| i - orig_cap_count + new_cap_count)
        .collect()
}

pub(super) fn break_cyclic_closure_letrecs_in_expr(
    expr: CoreExpr,
    syms: &mut SymTable,
    func_map: &mut SymIdMap<CoreFunc>,
    new_funcs: &mut Vec<CoreFunc>,
    counter: &mut usize,
    changed: &mut bool,
) -> CoreExpr {
    let expr = map_expr_children(expr, &mut |child| {
        break_cyclic_closure_letrecs_in_expr(child, syms, func_map, new_funcs, counter, changed)
    });
    let CoreExpr::LetRec { mut bindings, body } = expr else {
        return expr;
    };
    if bindings.is_empty() {
        return CoreExpr::LetRec { bindings, body };
    }
    let mut name_to_idx: BTreeMap<SymId, usize> = BTreeMap::new();
    for (idx, bind) in bindings.iter().enumerate() {
        if syms.resolve(bind.name).is_empty() || name_to_idx.insert(bind.name, idx).is_some() {
            return CoreExpr::LetRec { bindings, body };
        }
    }
    let mut adj = vec![Vec::new(); bindings.len()];
    for (idx, bind) in bindings.iter().enumerate() {
        let mut fv = BTreeSet::new();
        collect_free_vars(&bind.value, &mut fv);
        for v in &fv {
            if let Some(&dep) = name_to_idx.get(v) {
                adj[idx].push(dep);
            }
        }
    }
    let sccs = crate::sym::tarjan_sccs(&adj);
    for scc in sccs {
        let is_cyclic = scc.len() > 1 || adj[scc[0]].contains(&scc[0]);
        if !is_cyclic {
            continue;
        }
        let scc_names: BTreeSet<SymId> = scc.iter().map(|&i| bindings[i].name).collect();
        let mut shapes: Vec<(usize, CyclicClosureShape)> = Vec::with_capacity(scc.len());
        let mut all_match = true;
        for &idx in &scc {
            if let Some(shape) = extract_cyclic_closure_shape(&bindings[idx].value) {
                let (fn_sym, cap_len) = match &shape {
                    CyclicClosureShape::Closure { func, captures }
                    | CyclicClosureShape::NewtypeClosure { func, captures, .. } => {
                        (*func, captures.len())
                    }
                };
                if func_map
                    .get(fn_sym)
                    .is_some_and(|f| f.params.len() >= cap_len)
                {
                    shapes.push((idx, shape));
                } else {
                    all_match = false;
                    break;
                }
            } else {
                all_match = false;
                break;
            }
        }
        if !all_match {
            continue;
        }

        let mut shared_ext_caps: Vec<CoreExpr> = Vec::new();
        let mut shared_ext_types: Vec<ValType> = Vec::new();
        let mut valid_caps = true;
        for (_, shape) in &shapes {
            let (fn_sym, captures) = match shape {
                CyclicClosureShape::Closure { func, captures }
                | CyclicClosureShape::NewtypeClosure { func, captures, .. } => (*func, captures),
            };
            let orig_fn = &func_map[fn_sym];
            for (cidx, cap) in captures.iter().enumerate() {
                let mut fv = BTreeSet::new();
                collect_free_vars(cap, &mut fv);
                if fv.iter().any(|v| scc_names.contains(v)) {
                    if let Some((target, _)) = unwrap_forced_var(cap)
                        && scc_names.contains(&target)
                    {
                        continue;
                    }
                    valid_caps = false;
                    break;
                }
                if !shared_ext_caps.iter().any(|e| e == cap) {
                    shared_ext_caps.push(cap.clone());
                    let ty = orig_fn
                        .param_types
                        .get(cidx)
                        .copied()
                        .unwrap_or_else(|| expr_result_val_type(cap));
                    shared_ext_types.push(ty);
                }
            }
            if !valid_caps {
                break;
            }
        }
        if !valid_caps {
            continue;
        }

        let group_id = *counter;
        *counter += 1;
        let env_param_names: Vec<String> = (0..shared_ext_caps.len())
            .map(|i| format!("__acyc_env_{group_id}_{i}"))
            .collect();
        let env_param_syms: Vec<SymId> = env_param_names.iter().map(|n| syms.intern(n)).collect();
        let env_param_vars: Vec<CoreExpr> =
            env_param_syms.iter().copied().map(CoreExpr::Var).collect();

        let mut new_fn_syms: BTreeMap<SymId, (SymId, String)> = BTreeMap::new();
        for (idx, shape) in &shapes {
            let orig_fn_sym = match shape {
                CyclicClosureShape::Closure { func, .. }
                | CyclicClosureShape::NewtypeClosure { func, .. } => *func,
            };
            let fresh_name = format!(
                "{orig}__acyc_{group_id}_{idx}",
                orig = syms.resolve(orig_fn_sym)
            );
            let fresh_sym = syms.intern(&fresh_name);
            new_fn_syms.insert(bindings[*idx].name, (fresh_sym, fresh_name));
        }

        for (idx, shape) in &shapes {
            let (orig_fn_sym, orig_captures) = match shape {
                CyclicClosureShape::Closure { func, captures }
                | CyclicClosureShape::NewtypeClosure { func, captures, .. } => (*func, captures),
            };
            let orig_fn = func_map[orig_fn_sym].clone();
            let orig_cap_count = orig_captures.len();
            let new_cap_count = env_param_names.len();

            let mut new_params = env_param_names.clone();
            new_params.extend(orig_fn.params.iter().skip(orig_cap_count).cloned());
            let mut new_param_types = shared_ext_types.clone();
            new_param_types.extend(orig_fn.param_types.iter().skip(orig_cap_count).copied());

            let mut let_wraps: Vec<(SymId, CoreExpr)> = Vec::new();
            for (cidx, cap) in orig_captures.iter().enumerate() {
                let Some(orig_param) = orig_fn.params.get(cidx) else {
                    continue;
                };
                let orig_param_sym = syms.intern(orig_param);
                if let Some((target, was_forced)) = unwrap_forced_var(cap)
                    && let Some(&target_idx) = name_to_idx.get(&target)
                    && let Some((_, target_shape)) = shapes.iter().find(|(i, _)| *i == target_idx)
                {
                    let target_fn_sym = new_fn_syms[&target].0;
                    let rebuilt = match target_shape {
                        CyclicClosureShape::Closure { .. } => CoreExpr::Closure {
                            func: target_fn_sym,
                            captures: env_param_vars.clone(),
                        },
                        CyclicClosureShape::NewtypeClosure { tag, ctor_name, .. } => {
                            CoreExpr::MakeCon {
                                tag: *tag,
                                ctor_name: *ctor_name,
                                fields: vec![CoreExpr::Closure {
                                    func: target_fn_sym,
                                    captures: env_param_vars.clone(),
                                }],
                            }
                        }
                    };
                    let rhs = if was_forced {
                        CoreExpr::Force(Box::new(rebuilt))
                    } else {
                        rebuilt
                    };
                    let_wraps.push((orig_param_sym, rhs));
                } else if let Some(ext_pos) = shared_ext_caps.iter().position(|e| e == cap) {
                    let_wraps.push((orig_param_sym, CoreExpr::Var(env_param_syms[ext_pos])));
                }
            }

            let mut new_body = orig_fn.body;
            for (pname, rhs) in let_wraps.into_iter().rev() {
                new_body = CoreExpr::Let {
                    name: pname,
                    value: Box::new(rhs),
                    body: Box::new(new_body),
                    purity: Purity::TotalPure,
                };
            }

            let (fresh_sym, fresh_name) = new_fn_syms[&bindings[*idx].name].clone();
            let new_fn = CoreFunc {
                name: fresh_name,
                is_pub: false,
                params: new_params,
                param_types: new_param_types,
                ret_type: orig_fn.ret_type,
                erased_params: shift_param_index_set(
                    &orig_fn.erased_params,
                    orig_cap_count,
                    new_cap_count,
                ),
                unique_params: shift_param_index_set(
                    &orig_fn.unique_params,
                    orig_cap_count,
                    new_cap_count,
                ),
                constraints: orig_fn.constraints,
                assumes: orig_fn.assumes,
                inline_hint: orig_fn.inline_hint,
                purity: orig_fn.purity,
                body: new_body,
            };
            func_map.insert(fresh_sym, new_fn.clone());
            new_funcs.push(new_fn);

            let new_rhs = match shape {
                CyclicClosureShape::Closure { .. } => CoreExpr::Closure {
                    func: fresh_sym,
                    captures: shared_ext_caps.clone(),
                },
                CyclicClosureShape::NewtypeClosure { tag, ctor_name, .. } => CoreExpr::MakeCon {
                    tag: *tag,
                    ctor_name: *ctor_name,
                    fields: vec![CoreExpr::Closure {
                        func: fresh_sym,
                        captures: shared_ext_caps.clone(),
                    }],
                },
            };
            bindings[*idx].value = new_rhs;
        }
        *changed = true;
    }

    CoreExpr::LetRec { bindings, body }
}

/// Read-only scan returning `true` if `program` contains any `LetRec` binding group
/// that may need cyclic-closure breaking. Performs zero `CoreFunc` clones.
#[must_use]
pub fn has_cyclic_closure_letrec(program: &CoreProgram) -> bool {
    program
        .funcs
        .iter()
        .any(|f| expr_has_cyclic_closure_letrec_candidate(&f.body, &program.syms))
}

pub(super) fn expr_has_cyclic_closure_letrec_candidate(root: &CoreExpr, syms: &SymTable) -> bool {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::LetRec { bindings, body } => {
                if !bindings.is_empty() && letrec_has_cyclic_closure_candidate(bindings, syms) {
                    return true;
                }
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::Force(inner)
            | CoreExpr::Resume(inner)
            | CoreExpr::Throw(inner)
            | CoreExpr::Assume { body: inner, .. }
            | CoreExpr::RecordGet { record: inner, .. } => stack.push(inner),
            CoreExpr::Join { body, cont, .. } => {
                stack.push(body);
                stack.push(cont);
            }
            CoreExpr::Jump { args, .. }
            | CoreExpr::Prim { args, .. }
            | CoreExpr::App { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. } => stack.extend(args.iter()),
            CoreExpr::MakeCon { fields, .. } => stack.extend(fields.iter()),
            CoreExpr::Closure { captures, .. } => stack.extend(captures.iter()),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args.iter());
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for alt in alts {
                    stack.push(&alt.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            CoreExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased
            | CoreExpr::MakeEffectWitness { .. } => {}
        }
    }
    false
}

pub(super) fn letrec_has_cyclic_closure_candidate(
    bindings: &[CoreRecBinding],
    syms: &SymTable,
) -> bool {
    if bindings.is_empty() {
        return false;
    }
    let mut name_to_idx: BTreeMap<SymId, usize> = BTreeMap::new();
    for (idx, bind) in bindings.iter().enumerate() {
        if syms.resolve(bind.name).is_empty() || name_to_idx.insert(bind.name, idx).is_some() {
            return false;
        }
    }
    let mut adj = vec![Vec::new(); bindings.len()];
    for (idx, bind) in bindings.iter().enumerate() {
        let mut fv = BTreeSet::new();
        collect_free_vars(&bind.value, &mut fv);
        for v in &fv {
            if let Some(&dep) = name_to_idx.get(v) {
                adj[idx].push(dep);
            }
        }
    }
    crate::sym::tarjan_sccs(&adj).into_iter().any(|scc| {
        let is_cyclic = scc.len() > 1 || adj[scc[0]].contains(&scc[0]);
        if !is_cyclic {
            return false;
        }
        scc.iter()
            .all(|&idx| extract_cyclic_closure_shape(&bindings[idx].value).is_some())
    })
}

/// Breaks cyclic closure `LetRec` binding groups in place by lifting shared-environment
/// closure helpers. Performs zero `CoreFunc` clones when no cyclic closure `LetRec` exists,
/// and clones only referenced helper source functions otherwise.
pub fn break_cyclic_closure_letrecs(program: &mut CoreProgram) {
    let mut candidate_idxs = Vec::new();
    let mut referenced_fns: BTreeSet<SymId> = BTreeSet::new();
    for (i, f) in program.funcs.iter().enumerate() {
        if collect_cyclic_closure_candidates(&f.body, &program.syms, &mut referenced_fns) {
            candidate_idxs.push(i);
        }
    }
    if candidate_idxs.is_empty() {
        return;
    }
    let mut func_map: SymIdMap<CoreFunc> = SymIdMap::new();
    for f in &program.funcs {
        if let Some(id) = program.syms.get(&f.name)
            && referenced_fns.contains(&id)
        {
            func_map.insert(id, f.clone());
        }
    }
    let mut new_funcs: Vec<CoreFunc> = Vec::new();
    let mut counter = 0usize;
    let mut changed = false;
    for i in candidate_idxs {
        let body = std::mem::replace(&mut program.funcs[i].body, CoreExpr::UnitLit);
        program.funcs[i].body = break_cyclic_closure_letrecs_in_expr(
            body,
            &mut program.syms,
            &mut func_map,
            &mut new_funcs,
            &mut counter,
            &mut changed,
        );
    }
    if changed {
        program.funcs.extend(new_funcs);
        program.rebuild_func_index();
    }
}

fn collect_cyclic_closure_candidates(
    root: &CoreExpr,
    syms: &SymTable,
    referenced_fns: &mut BTreeSet<SymId>,
) -> bool {
    let mut found = false;
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::LetRec { bindings, body } => {
                if !bindings.is_empty() && letrec_has_cyclic_closure_candidate(bindings, syms) {
                    found = true;
                    for b in bindings {
                        if let Some(shape) = extract_cyclic_closure_shape(&b.value) {
                            let fn_sym = match shape {
                                CyclicClosureShape::Closure { func, .. }
                                | CyclicClosureShape::NewtypeClosure { func, .. } => func,
                            };
                            referenced_fns.insert(fn_sym);
                        }
                    }
                }
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::Force(inner)
            | CoreExpr::Resume(inner)
            | CoreExpr::Throw(inner)
            | CoreExpr::Assume { body: inner, .. }
            | CoreExpr::RecordGet { record: inner, .. } => stack.push(inner),
            CoreExpr::Join { body, cont, .. } => {
                stack.push(body);
                stack.push(cont);
            }
            CoreExpr::Jump { args, .. }
            | CoreExpr::Prim { args, .. }
            | CoreExpr::App { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. } => stack.extend(args.iter()),
            CoreExpr::MakeCon { fields, .. } => stack.extend(fields.iter()),
            CoreExpr::Closure { captures, .. } => stack.extend(captures.iter()),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args.iter());
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for alt in alts {
                    stack.push(&alt.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            CoreExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased
            | CoreExpr::MakeEffectWitness { .. } => {}
        }
    }
    found
}
