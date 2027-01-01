use super::*;

pub(super) fn expr_node_count(expr: &CoreExpr) -> usize {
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
        | CoreExpr::MakeEffectWitness { .. } => 1,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            1 + expr_node_count(e)
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => 1 + expr_node_count(value) + expr_node_count(body),
        CoreExpr::LetRec { bindings, body } => {
            1 + bindings
                .iter()
                .map(|b| expr_node_count(&b.value))
                .sum::<usize>()
                + expr_node_count(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => 1 + args.iter().map(expr_node_count).sum::<usize>(),
        CoreExpr::CallClosure { closure, args, .. } => {
            1 + expr_node_count(closure) + args.iter().map(expr_node_count).sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => 1 + expr_node_count(cond) + expr_node_count(then_br) + expr_node_count(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            1 + expr_node_count(scrutinee)
                + alts
                    .iter()
                    .map(|a| 1 + expr_node_count(&a.body))
                    .sum::<usize>()
                + default.as_deref().map_or(0, expr_node_count)
        }
        CoreExpr::Handle { .. } => 100,
        CoreExpr::While { cond, body } => 1 + expr_node_count(cond) + expr_node_count(body),
        CoreExpr::Throw(e) => 1 + expr_node_count(e),
        CoreExpr::RecordMake { fields } => {
            1 + fields
                .iter()
                .map(|(_, v)| expr_node_count(v))
                .sum::<usize>()
        }
        CoreExpr::RecordGet { record, .. } => 1 + expr_node_count(record),
        CoreExpr::RecordSet { record, value, .. } => {
            1 + expr_node_count(record) + expr_node_count(value)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            1 + expr_node_count(body) + expr_node_count(handler)
        }
    }
}

pub(super) fn has_control_ops(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args.iter().any(has_control_ops),
        CoreExpr::Perform { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::Resume(_)
        | CoreExpr::Join { .. }
        | CoreExpr::Jump { .. }
        | CoreExpr::While { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::TryCatch { .. } => true,
        CoreExpr::Force(e) | CoreExpr::Assume { body: e, .. } => has_control_ops(e),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            has_control_ops(value) || has_control_ops(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| has_control_ops(&b.value)) || has_control_ops(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. } => args.iter().any(has_control_ops),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_control_ops(closure) || args.iter().any(has_control_ops)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => has_control_ops(cond) || has_control_ops(then_br) || has_control_ops(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_control_ops(scrutinee)
                || alts.iter().any(|a| has_control_ops(&a.body))
                || default.as_deref().is_some_and(has_control_ops)
        }
        _ => false,
    }
}

pub(super) fn rename_bound_vars(
    expr: CoreExpr,
    syms: &mut SymTable,
    renames: &mut BTreeMap<SymId, SymId>,
    fresh: &mut usize,
) -> CoreExpr {
    match expr {
        CoreExpr::Var(n) => CoreExpr::Var(renames.get(&n).copied().unwrap_or(n)),
        CoreExpr::Assume { pred, body } => {
            let map_pred_name = |v: String| -> String {
                if let Some(id) = syms.get(&v)
                    && let Some(&new_id) = renames.get(&id)
                {
                    syms.resolve(new_id).to_owned()
                } else {
                    v
                }
            };
            let new_pred = match pred {
                ConstraintPred::GtZero(v) => ConstraintPred::GtZero(map_pred_name(v)),
                ConstraintPred::GeZero(v) => ConstraintPred::GeZero(map_pred_name(v)),
                ConstraintPred::NeZero(v) => ConstraintPred::NeZero(map_pred_name(v)),
            };
            CoreExpr::Assume {
                pred: new_pred,
                body: Box::new(rename_bound_vars(*body, syms, renames, fresh)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = rename_bound_vars(*value, syms, renames, fresh);
            let old = renames.get(&name).copied();
            *fresh += 1;
            let new_name_str = format!("{}__inl{}", syms.resolve(name), *fresh);
            let new_name = syms.intern_owned(new_name_str);
            renames.insert(name, new_name);
            let new_body = rename_bound_vars(*body, syms, renames, fresh);
            if let Some(prev) = old {
                renames.insert(name, prev);
            } else {
                renames.remove(&name);
            }
            CoreExpr::Let {
                name: new_name,
                value: Box::new(new_val),
                body: Box::new(new_body),
                purity,
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let old = renames.get(&name).copied();
            *fresh += 1;
            let new_name_str = format!("{}__inl{}", syms.resolve(name), *fresh);
            let new_name = syms.intern_owned(new_name_str);
            renames.insert(name, new_name);
            let new_val = rename_bound_vars(*value, syms, renames, fresh);
            let new_body = rename_bound_vars(*body, syms, renames, fresh);
            if let Some(prev) = old {
                renames.insert(name, prev);
            } else {
                renames.remove(&name);
            }
            CoreExpr::LetThunk {
                name: new_name,
                cycle_mode,
                value: Box::new(new_val),
                body: Box::new(new_body),
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut saved = Vec::with_capacity(bindings.len());
            let mut new_names = Vec::with_capacity(bindings.len());
            for b in &bindings {
                saved.push((b.name, renames.get(&b.name).copied()));
                *fresh += 1;
                let nn_str = format!("{}__inl{}", syms.resolve(b.name), *fresh);
                let nn = syms.intern_owned(nn_str);
                renames.insert(b.name, nn);
                new_names.push(nn);
            }
            let new_bindings = bindings
                .into_iter()
                .zip(new_names)
                .map(|(b, nn)| CoreRecBinding {
                    name: nn,
                    cycle_mode: b.cycle_mode,
                    value: rename_bound_vars(b.value, syms, renames, fresh),
                })
                .collect();
            let new_body = rename_bound_vars(*body, syms, renames, fresh);
            for (orig, prev) in saved {
                if let Some(p) = prev {
                    renames.insert(orig, p);
                } else {
                    renames.remove(&orig);
                }
            }
            CoreExpr::LetRec {
                bindings: new_bindings,
                body: Box::new(new_body),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_scrut = rename_bound_vars(*scrutinee, syms, renames, fresh);
            let mut new_alts = Vec::with_capacity(alts.len());
            for a in alts {
                let mut saved = Vec::with_capacity(a.bindings.len());
                let mut new_bindings = Vec::with_capacity(a.bindings.len());
                for b in a.bindings {
                    saved.push((b, renames.get(&b).copied()));
                    *fresh += 1;
                    let nb_str = format!("{}__inl{}", syms.resolve(b), *fresh);
                    let nb = syms.intern_owned(nb_str);
                    renames.insert(b, nb);
                    new_bindings.push(nb);
                }
                let nb = rename_bound_vars(a.body, syms, renames, fresh);
                for (b, prev) in saved {
                    if let Some(p) = prev {
                        renames.insert(b, p);
                    } else {
                        renames.remove(&b);
                    }
                }
                new_alts.push(CoreAlt {
                    tag: a.tag,
                    ctor_name: a.ctor_name,
                    bindings: new_bindings,
                    body: nb,
                });
            }
            let new_def = default.map(|d| Box::new(rename_bound_vars(*d, syms, renames, fresh)));
            CoreExpr::Case {
                scrutinee: Box::new(new_scrut),
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = rename_bound_vars(*body, syms, renames, fresh);
            let old = renames.get(&catch_var).copied();
            *fresh += 1;
            let new_cv_str = format!("{}__inl{}", syms.resolve(catch_var), *fresh);
            let new_cv = syms.intern_owned(new_cv_str);
            renames.insert(catch_var, new_cv);
            let new_handler = rename_bound_vars(*handler, syms, renames, fresh);
            if let Some(prev) = old {
                renames.insert(catch_var, prev);
            } else {
                renames.remove(&catch_var);
            }
            CoreExpr::TryCatch {
                body: Box::new(new_body),
                catch_var: new_cv,
                handler: Box::new(new_handler),
            }
        }
        other => map_expr_children(other, &mut |c| rename_bound_vars(c, syms, renames, fresh)),
    }
}

pub(super) fn propagate_tail_flag(expr: CoreExpr, allow_tail: bool) -> CoreExpr {
    if allow_tail {
        return expr;
    }
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App { func, args, .. } => CoreExpr::App {
            func,
            args,
            is_tail: false,
        },
        CoreExpr::CallClosure { closure, args, .. } => CoreExpr::CallClosure {
            closure,
            args,
            is_tail: false,
        },
        other => other,
    })
}

pub(super) fn expr_produces_unboxed_con(expr: &CoreExpr, syms: &SymTable) -> bool {
    match expr {
        CoreExpr::MakeCon { ctor_name, .. } => {
            let name = syms.resolve(*ctor_name);
            name.starts_with("_UTuple") || name.starts_with("_USum")
        }
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::Assume { body, .. } => expr_produces_unboxed_con(body, syms),
        CoreExpr::If {
            then_br, else_br, ..
        } => expr_produces_unboxed_con(then_br, syms) || expr_produces_unboxed_con(else_br, syms),
        CoreExpr::Case { alts, default, .. } => {
            alts.iter()
                .any(|a| expr_produces_unboxed_con(&a.body, syms))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_produces_unboxed_con(d, syms))
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineBudget {
    pub default_max_nodes: usize,
    pub inlinable_max_nodes: usize,
    pub always_max_nodes: usize,
    pub multi_use_max_calls: usize,
    pub callsite_cost_budget: usize,
    pub caller_max_nodes: usize,
    pub max_program_growth_nodes: usize,
}

impl InlineBudget {
    pub const DEFAULT_MAX_NODES: usize = 32;
    pub const INLINABLE_MAX_NODES: usize = 128;
    pub const ALWAYS_MAX_NODES: usize = 256;
    pub const MULTI_USE_MAX_CALLS: usize = 8;
    pub const CALLSITE_COST_BUDGET: usize = 128;
    pub const CALLER_MAX_NODES: usize = 2048;

    #[must_use]
    pub fn for_total_nodes(initial_total_nodes: usize) -> Self {
        Self {
            default_max_nodes: Self::DEFAULT_MAX_NODES,
            inlinable_max_nodes: Self::INLINABLE_MAX_NODES,
            always_max_nodes: Self::ALWAYS_MAX_NODES,
            multi_use_max_calls: Self::MULTI_USE_MAX_CALLS,
            callsite_cost_budget: Self::CALLSITE_COST_BUDGET,
            caller_max_nodes: Self::CALLER_MAX_NODES,
            max_program_growth_nodes: (initial_total_nodes / 2).max(4096),
        }
    }
}

pub(super) fn count_static_fn_refs(
    expr: &CoreExpr,
    syms: &SymTable,
    fn_syms: &RefSymTable<'_>,
    counts: &mut [usize],
) {
    let mut stack = Vec::with_capacity(64);
    stack.push(expr);
    while let Some(cur) = stack.pop() {
        match cur {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(syms.resolve(*func)) {
                    counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = fn_syms.get(syms.resolve(*func)) {
                    counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                }
                stack.extend(captures);
            }
            CoreExpr::CallClosure { closure, args, .. } => {
                match closure.as_ref() {
                    CoreExpr::Var(func) => {
                        if let Some(id) = fn_syms.get(syms.resolve(*func)) {
                            counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                        }
                    }
                    CoreExpr::Force(inner) => {
                        if let CoreExpr::Var(func) = inner.as_ref()
                            && let Some(id) = fn_syms.get(syms.resolve(*func))
                        {
                            counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                        } else {
                            stack.push(inner);
                        }
                    }
                    other => stack.push(other),
                }
                stack.extend(args);
            }
            CoreExpr::Let { value, body, .. }
            | CoreExpr::LetThunk { value, body, .. }
            | CoreExpr::Join {
                body, cont: value, ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Assume { body: e, .. }
            | CoreExpr::Throw(e)
            | CoreExpr::RecordGet { record: e, .. } => {
                stack.push(e);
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
            CoreExpr::Prim { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::Jump { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. } => {
                stack.extend(args);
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
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, ret_body)) = ret {
                    stack.push(ret_body);
                }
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
}

#[derive(Clone)]
pub(super) struct InlineCandidate {
    params: Vec<SymId>,
    body: CoreExpr,
    nodes: usize,
    is_always: bool,
    is_single_use: bool,
}

pub fn inline_small_funcs(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) -> bool {
    let initial_total_nodes: usize = program.funcs.iter().map(|f| expr_node_count(&f.body)).sum();
    let budget = InlineBudget::for_total_nodes(initial_total_nodes);
    inline_small_funcs_with_budget(program, fresh, stats, budget)
}

pub fn inline_small_funcs_with_budget(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
    budget: InlineBudget,
) -> bool {
    inline_small_funcs_budget_tracked(program, fresh, stats, budget).0
}

pub(super) fn inline_small_funcs_budget_tracked(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
    budget: InlineBudget,
) -> (bool, usize) {
    if program.funcs.is_empty() {
        return (false, 0);
    }
    program.rebuild_func_index();
    let mut fn_syms = RefSymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        fn_syms.intern(&f.name);
    }
    let n = fn_syms.len();
    let mut adj = vec![Vec::new(); n];
    let mut seen_edges = BitSet::with_bits(n);
    let mut call_counts = vec![0usize; n];
    for f in &program.funcs {
        let id = fn_syms.get(&f.name).expect("interned").as_usize();
        seen_edges.clear();
        adj[id].clear();
        collect_app_target_ids(
            &f.body,
            &program.syms,
            &fn_syms,
            &mut seen_edges,
            &mut adj[id],
        );
        count_static_fn_refs(&f.body, &program.syms, &fn_syms, &mut call_counts);
    }

    let mut non_rec_candidates: SymIdMap<InlineCandidate> = SymIdMap::new();
    let mut visited = BitSet::with_bits(n);
    let mut stack = Vec::with_capacity(16);
    for f in &program.funcs {
        let id = fn_syms.get(&f.name).expect("interned").as_usize();
        if f.name == "main"
            || f.params.is_empty()
            || f.inline_hint == InlineHint::Never
            || is_recursive_in_graph_id(id, &adj, &mut visited, &mut stack)
        {
            continue;
        }
        let mut max_nodes = match f.inline_hint {
            InlineHint::Always => budget.always_max_nodes,
            InlineHint::Inlinable => budget.inlinable_max_nodes,
            InlineHint::None => budget.default_max_nodes,
            InlineHint::Never => continue,
        };
        if f.inline_hint == InlineHint::None && expr_produces_unboxed_con(&f.body, &program.syms) {
            max_nodes = max_nodes.max(budget.inlinable_max_nodes);
        }
        let purity_ok = match f.inline_hint {
            InlineHint::Always => f.purity <= Purity::MutOrHostEffect,
            InlineHint::Inlinable | InlineHint::None => f.purity <= Purity::PartialPure,
            InlineHint::Never => false,
        };
        let nodes = expr_node_count(&f.body);
        if !purity_ok || nodes > max_nodes || has_control_ops(&f.body) {
            continue;
        }
        let count = call_counts[id];
        let is_always = f.inline_hint == InlineHint::Always;
        let is_single_use = count == 1;
        if count == 0 {
            continue;
        }
        if !is_always && !is_single_use {
            if count > budget.multi_use_max_calls {
                continue;
            }
            if nodes > 16 && count.saturating_mul(nodes) > budget.callsite_cost_budget {
                continue;
            }
        }
        let fn_sym = program.syms.get(&f.name).expect("indexed");
        let param_syms = f.params.iter().map(|p| program.syms.intern(p)).collect();
        non_rec_candidates.insert(
            fn_sym,
            InlineCandidate {
                params: param_syms,
                body: f.body.clone(),
                nodes,
                is_always,
                is_single_use,
            },
        );
    }
    drop(fn_syms);
    if non_rec_candidates.is_empty() {
        return (false, 0);
    }

    let instantiate_inline = |ps: &[SymId],
                              tmpl: CoreExpr,
                              args: Vec<CoreExpr>,
                              is_tail: bool,
                              syms: &mut SymTable,
                              fresh: &mut usize,
                              stats: &mut OptimizationStats|
     -> CoreExpr {
        let mut renames = BTreeMap::new();
        let mut bound_names = Vec::with_capacity(ps.len());
        for &p in ps {
            *fresh += 1;
            let np_str = format!("{}__inl{}", syms.resolve(p), *fresh);
            let np = syms.intern_owned(np_str);
            renames.insert(p, np);
            bound_names.push(np);
        }
        let mut inlined = rename_bound_vars(tmpl, syms, &mut renames, fresh);
        inlined = propagate_tail_flag(inlined, is_tail);
        for (pname, arg) in bound_names.into_iter().zip(args).rev() {
            let pur = infer_expr_purity(&arg);
            inlined = CoreExpr::Let {
                name: pname,
                value: Box::new(arg),
                body: Box::new(inlined),
                purity: pur,
            };
        }
        stats.inlined_calls += 1;
        inlined
    };

    let mut changed = false;
    let mut added_nodes = 0usize;
    let syms = &mut program.syms;
    for f in &mut program.funcs {
        let fn_sym = syms.intern(&f.name);
        let caller_nodes = expr_node_count(&f.body);
        let caller_too_big = caller_nodes > budget.caller_max_nodes;
        let new_body = rewrite_bottom_up(
            std::mem::replace(&mut f.body, CoreExpr::UnitLit),
            &mut |e| match e {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                } if func != fn_sym => {
                    if let Some(cand) = non_rec_candidates.get(func)
                        && cand.params.len() == args.len()
                        && (!caller_too_big || cand.is_always || cand.is_single_use)
                    {
                        let delta = cand.nodes.saturating_add(args.len()).saturating_sub(1);
                        if added_nodes.saturating_add(delta) <= budget.max_program_growth_nodes {
                            let tmpl = cand.body.clone();
                            added_nodes = added_nodes.saturating_add(delta);
                            changed = true;
                            return instantiate_inline(
                                &cand.params,
                                tmpl,
                                args,
                                is_tail,
                                syms,
                                fresh,
                                stats,
                            );
                        }
                    }
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }
                }
                CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail,
                } => {
                    let target = match closure.as_ref() {
                        CoreExpr::Closure { func, captures } => {
                            Some((*func, captures.as_slice(), 2usize))
                        }
                        CoreExpr::Force(inner) => match inner.as_ref() {
                            CoreExpr::Closure { func, captures } => {
                                Some((*func, captures.as_slice(), 3usize))
                            }
                            CoreExpr::Var(func) => Some((*func, &[][..], 3usize)),
                            _ => None,
                        },
                        CoreExpr::Var(func) => Some((*func, &[][..], 2usize)),
                        _ => None,
                    };
                    if let Some((func, captures, overhead)) = target
                        && func != fn_sym
                        && let Some(cand) = non_rec_candidates.get(func)
                        && cand.params.len() == captures.len() + args.len()
                        && (!caller_too_big || cand.is_always || cand.is_single_use)
                    {
                        let total_args = captures.len() + args.len();
                        let delta = cand
                            .nodes
                            .saturating_add(total_args)
                            .saturating_sub(overhead);
                        if added_nodes.saturating_add(delta) <= budget.max_program_growth_nodes {
                            let tmpl = cand.body.clone();
                            let mut full_args = captures.to_vec();
                            full_args.extend(args);
                            added_nodes = added_nodes.saturating_add(delta);
                            changed = true;
                            return instantiate_inline(
                                &cand.params,
                                tmpl,
                                full_args,
                                is_tail,
                                syms,
                                fresh,
                                stats,
                            );
                        }
                    }
                    CoreExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    }
                }
                other => other,
            },
        );
        f.body = new_body;
    }
    (changed, added_nodes)
}
