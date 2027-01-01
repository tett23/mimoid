use super::*;

/// Marks `is_tail` on all `App` and `CallClosure` expressions according to whether they
/// occupy a strict tail position that does not cross exception or effect handler boundaries.
pub(super) fn mark_tail_positions(program: &mut CoreProgram) {
    for func in &mut program.funcs {
        mark_tail_positions_expr(&mut func.body, true);
    }
}

pub(super) fn mark_tail_positions_expr(expr: &mut CoreExpr, in_tail: bool) {
    match expr {
        CoreExpr::App { args, is_tail, .. } => {
            *is_tail = in_tail;
            for arg in args {
                mark_tail_positions_expr(arg, false);
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            *is_tail = in_tail;
            mark_tail_positions_expr(closure, false);
            for arg in args {
                mark_tail_positions_expr(arg, false);
            }
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            mark_tail_positions_expr(value, false);
            mark_tail_positions_expr(body, in_tail);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                mark_tail_positions_expr(&mut b.value, false);
            }
            mark_tail_positions_expr(body, in_tail);
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            mark_tail_positions_expr(cond, false);
            mark_tail_positions_expr(then_br, in_tail);
            mark_tail_positions_expr(else_br, in_tail);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            mark_tail_positions_expr(scrutinee, false);
            for alt in alts {
                mark_tail_positions_expr(&mut alt.body, in_tail);
            }
            if let Some(def) = default {
                mark_tail_positions_expr(def, in_tail);
            }
        }
        CoreExpr::Join { body, cont, .. } => {
            mark_tail_positions_expr(body, in_tail);
            mark_tail_positions_expr(cont, in_tail);
        }
        CoreExpr::Assume { body, .. } => {
            mark_tail_positions_expr(body, in_tail);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            mark_tail_positions_expr(body, false);
            mark_tail_positions_expr(handler, in_tail);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Throw(e) => {
            mark_tail_positions_expr(e, false);
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            for arg in args {
                mark_tail_positions_expr(arg, false);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            mark_tail_positions_expr(body, false);
            for h in handlers {
                mark_tail_positions_expr(&mut h.body, false);
            }
            if let Some((_, ret_body)) = ret {
                mark_tail_positions_expr(ret_body, false);
            }
        }
        CoreExpr::While { cond, body } => {
            mark_tail_positions_expr(cond, false);
            mark_tail_positions_expr(body, false);
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                mark_tail_positions_expr(v, false);
            }
        }
        CoreExpr::RecordGet { record, .. } => {
            mark_tail_positions_expr(record, false);
        }
        CoreExpr::RecordSet { record, value, .. } => {
            mark_tail_positions_expr(record, false);
            mark_tail_positions_expr(value, false);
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

pub(super) const DIRECT_DEPTH_LIMIT: i64 = 64;

pub(super) fn rewrite_non_tail_recursion(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) {
    let cps_targets = find_non_tail_recursive_targets(program);
    if cps_targets.is_empty() {
        return;
    }

    ensure_trampoline_id_cont(program);

    let direct_targets: BTreeSet<SymId> = program
        .funcs
        .iter()
        .filter_map(|f| {
            let fid = program.syms.intern(&f.name);
            (cps_targets.contains(&fid) && !contains_non_tail_closure(&f.body)).then_some(fid)
        })
        .collect();

    let mut direct_bodies: BTreeMap<SymId, CoreExpr> = BTreeMap::new();
    for func in &program.funcs {
        if let Some(fid) = program.syms.get(&func.name)
            && direct_targets.contains(&fid)
        {
            direct_bodies.insert(fid, func.body.clone());
        }
    }

    let mut lifted_joins = Vec::new();
    let mut lifted_conts = Vec::new();
    let mut direct_funcs = Vec::new();
    let mut cps_funcs = Vec::new();
    let mut joined_targets = cps_targets.clone();

    // Lift any Join/Jump inside CPS target functions so continuations never cross block-local jumps.
    let syms = &mut program.syms;
    for func in &mut program.funcs {
        let fid = syms.intern(&func.name);
        if cps_targets.contains(&fid) && contains_join(&func.body) {
            let mut scope: BTreeSet<SymId> = func.params.iter().map(|p| syms.intern(p)).collect();
            let lifted_body = lift_joins_for_cps(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                syms,
                &mut scope,
                fresh,
                &mut lifted_joins,
                false,
            );
            func.body = lifted_body;
        }
    }
    for jf in &lifted_joins {
        let jid = syms.intern(&jf.name);
        joined_targets.insert(jid);
    }
    program.funcs.extend(lifted_joins);

    if !direct_targets.is_empty() {
        ensure_trampoline_id_closure(program);
    }

    let syms = &mut program.syms;
    let tramp_id_sym = syms.intern("__tramp_id");
    let tramp_id_closure_sym = syms.intern("__tramp_id_closure");
    let mut known_top_fns: BTreeSet<SymId> =
        program.funcs.iter().map(|f| syms.intern(&f.name)).collect();
    for &t in &joined_targets {
        let cps_sym = syms.intern_owned(format!("{}__1cps", syms.resolve(t)));
        known_top_fns.insert(cps_sym);
    }
    for &t in &direct_targets {
        let dir_sym = syms.intern_owned(format!("{}__1direct", syms.resolve(t)));
        known_top_fns.insert(dir_sym);
    }

    for func in &mut program.funcs {
        let fid = syms.intern(&func.name);
        if !joined_targets.contains(&fid) {
            continue;
        }
        let cps_name = format!("{name}__1cps", name = func.name);
        let cps_sym = syms.intern(&cps_name);
        let k_var_name = format!("__tramp_k_{}", *fresh);
        let k_var = syms.intern(&k_var_name);
        *fresh += 1;

        let orig_body = std::mem::replace(&mut func.body, CoreExpr::UnitLit);
        let cps_body = cps_transform_expr(
            orig_body,
            k_var,
            syms,
            &joined_targets,
            &known_top_fns,
            fresh,
            &mut lifted_conts,
        );

        let returns_raw = matches!(func.ret_type, ValType::Scalar | ValType::Float64);
        let mut cps_params = func.params.clone();
        cps_params.push(k_var_name);
        let mut cps_param_types = func.param_types.clone();
        cps_param_types.push(ValType::HeapPtr);
        cps_funcs.push(CoreFunc {
            name: cps_name,
            is_pub: false,
            params: cps_params,
            param_types: cps_param_types,
            // The result comes from the continuation, which is a closure and returns a uniform
            // value. A raw type here would turn the tail calls between this function and its
            // continuations into ordinary calls (ADR 0235).
            ret_type: if returns_raw {
                ValType::Unknown
            } else {
                func.ret_type
            },
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: func.purity,
            body: cps_body,
        });

        let param_syms: Vec<SymId> = func.params.iter().map(|p| syms.intern(p)).collect();
        if let Some(raw_direct_body) = direct_bodies.remove(&fid) {
            let direct_name = format!("{name}__1direct", name = func.name);
            let direct_sym = syms.intern(&direct_name);
            let depth_var_name = format!("__depth_rem_{}", *fresh);
            let depth_var = syms.intern(&depth_var_name);
            *fresh += 1;
            let rewritten_direct =
                rewrite_calls_for_direct(raw_direct_body, syms, &direct_targets, depth_var);

            let mut fallback_args: Vec<CoreExpr> =
                param_syms.iter().copied().map(CoreExpr::Var).collect();
            fallback_args.push(CoreExpr::App {
                func: tramp_id_closure_sym,
                args: Vec::new(),
                is_tail: false,
            });
            let fallback = CoreExpr::App {
                func: cps_sym,
                args: fallback_args,
                // A raw result is converted, which must come after the exception check.
                is_tail: !returns_raw,
            };
            let mut bind_result = |value: CoreExpr| {
                let direct_res = syms.intern_owned(format!("__direct_res_{}", *fresh));
                *fresh += 1;
                CoreExpr::Let {
                    name: direct_res,
                    value: Box::new(value),
                    body: Box::new(CoreExpr::Var(direct_res)),
                    purity: func.purity,
                }
            };
            let choose = |fallback: CoreExpr, direct: CoreExpr| CoreExpr::If {
                cond: Box::new(CoreExpr::Prim {
                    op: PrimOp::Lt,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(depth_var), CoreExpr::IntLit(1)],
                }),
                then_br: Box::new(fallback),
                else_br: Box::new(direct),
            };
            // `f__1cps` returns a uniform value. Joining it with a raw direct result would box
            // every direct result, so each branch returns on its own (ADR 0235).
            let direct_body = if returns_raw {
                choose(bind_result(fallback), bind_result(rewritten_direct))
            } else {
                bind_result(choose(fallback, rewritten_direct))
            };

            let mut direct_params = func.params.clone();
            direct_params.push(depth_var_name);
            let mut direct_param_types = func.param_types.clone();
            direct_param_types.push(ValType::Scalar);
            direct_funcs.push(CoreFunc {
                name: direct_name,
                is_pub: false,
                params: direct_params,
                param_types: direct_param_types,
                ret_type: func.ret_type,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: func.purity,
                body: direct_body,
            });

            let mut wrapper_args: Vec<CoreExpr> =
                param_syms.into_iter().map(CoreExpr::Var).collect();
            wrapper_args.push(CoreExpr::IntLit(DIRECT_DEPTH_LIMIT));
            func.body = CoreExpr::App {
                func: direct_sym,
                args: wrapper_args,
                is_tail: true,
            };
        } else {
            let mut wrapper_args: Vec<CoreExpr> =
                param_syms.into_iter().map(CoreExpr::Var).collect();
            wrapper_args.push(CoreExpr::Closure {
                func: tramp_id_sym,
                captures: Vec::new(),
            });
            func.body = CoreExpr::App {
                func: cps_sym,
                args: wrapper_args,
                // A raw result is converted, which must come after the exception check.
                is_tail: !returns_raw,
            };
        }
        stats.cps_functions_converted += 1;
    }

    program.funcs.extend(direct_funcs);
    program.funcs.extend(cps_funcs);
    program.funcs.extend(lifted_conts);
    program.rebuild_func_index();
}

pub(super) fn rewrite_calls_for_direct(
    expr: CoreExpr,
    syms: &mut SymTable,
    direct_targets: &BTreeSet<SymId>,
    depth_var: SymId,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            mut args,
            is_tail,
        } if direct_targets.contains(&func) => {
            args.push(CoreExpr::Prim {
                op: PrimOp::Sub,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(depth_var), CoreExpr::IntLit(1)],
            });
            let dir_sym = syms.intern_owned(format!("{}__1direct", syms.resolve(func)));
            CoreExpr::App {
                func: dir_sym,
                args,
                is_tail,
            }
        }
        other => other,
    })
}

pub(super) fn ensure_trampoline_id_closure(program: &mut CoreProgram) {
    if program.funcs.iter().any(|f| f.name == "__tramp_id_closure") {
        return;
    }
    let tramp_id_sym = program.syms.intern("__tramp_id");
    program.add_func(CoreFunc {
        name: "__tramp_id_closure".to_owned(),
        is_pub: false,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::TotalPure,
        body: CoreExpr::Closure {
            func: tramp_id_sym,
            captures: Vec::new(),
        },
    });
}

pub(super) fn ensure_trampoline_id_cont(program: &mut CoreProgram) {
    if program.funcs.iter().any(|f| f.name == "__tramp_id") {
        return;
    }
    let x_sym = program.syms.intern("__tramp_x");
    program.add_func(CoreFunc {
        name: "__tramp_id".to_owned(),
        is_pub: false,
        params: vec!["__tramp_x".to_owned()],
        param_types: vec![ValType::Unknown],
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::TotalPure,
        body: CoreExpr::Var(x_sym),
    });
}

pub(super) fn find_non_tail_recursive_targets(program: &mut CoreProgram) -> BTreeSet<SymId> {
    let n = program.funcs.len();
    if n == 0 {
        return BTreeSet::new();
    }
    program.rebuild_func_index();
    let func_syms: Vec<SymId> = program
        .funcs
        .iter()
        .map(|f| program.syms.intern(&f.name))
        .collect();
    // A reference to a CAF reads its global cell instead of calling it, so it is not a
    // recursive edge and must keep its callee name (ADR 0162).
    let caf_syms: BTreeSet<SymId> = program
        .cafs
        .iter()
        .filter_map(|c| program.syms.get(&c.func))
        .collect();
    let mut adj = vec![Vec::<usize>::new(); n];
    for (i, f) in program.funcs.iter().enumerate() {
        let mut callees = BTreeSet::new();
        collect_referenced_funcs(&f.body, &mut callees);
        for c in callees {
            if caf_syms.contains(&c) {
                continue;
            }
            if let Some(&j) = program.func_by_sym.get(c) {
                adj[i].push(j);
            }
        }
    }

    let sccs = crate::sym::tarjan_sccs(&adj);

    let mut result = BTreeSet::new();
    for scc in sccs {
        let is_recursive = scc.len() > 1 || (scc.len() == 1 && adj[scc[0]].contains(&scc[0]));
        if !is_recursive {
            continue;
        }
        let scc_names: BTreeSet<SymId> = scc.iter().map(|&i| func_syms[i]).collect();
        let needs_cps = scc
            .iter()
            .any(|&i| has_non_tail_recursive_call(&program.funcs[i].body, &scc_names, true));
        if needs_cps {
            result.extend(scc_names);
        }
    }
    result
}

pub(super) fn collect_referenced_funcs(expr: &CoreExpr, out: &mut BTreeSet<SymId>) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            out.insert(*func);
            for a in args {
                collect_referenced_funcs(a, out);
            }
        }
        // Making a closure does not call it, so it is not a recursive edge (ADR 0237).
        CoreExpr::Closure { captures, .. } => {
            for c in captures {
                collect_referenced_funcs(c, out);
            }
        }
        CoreExpr::Var(name) => {
            out.insert(*name);
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            collect_referenced_funcs(value, out);
            collect_referenced_funcs(body, out);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_referenced_funcs(&b.value, out);
            }
            collect_referenced_funcs(body, out);
        }
        CoreExpr::Join { body, cont, .. } => {
            collect_referenced_funcs(body, out);
            collect_referenced_funcs(cont, out);
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            for a in args {
                collect_referenced_funcs(a, out);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_referenced_funcs(closure, out);
            for a in args {
                collect_referenced_funcs(a, out);
            }
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                collect_referenced_funcs(v, out);
            }
        }
        CoreExpr::RecordGet { record, .. } => {
            collect_referenced_funcs(record, out);
        }
        CoreExpr::RecordSet { record, value, .. } => {
            collect_referenced_funcs(record, out);
            collect_referenced_funcs(value, out);
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_referenced_funcs(cond, out);
            collect_referenced_funcs(then_br, out);
            collect_referenced_funcs(else_br, out);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_referenced_funcs(scrutinee, out);
            for a in alts {
                collect_referenced_funcs(&a.body, out);
            }
            if let Some(d) = default {
                collect_referenced_funcs(d, out);
            }
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            collect_referenced_funcs(e, out);
        }
        CoreExpr::Throw(e) => collect_referenced_funcs(e, out),
        CoreExpr::While { cond, body } => {
            collect_referenced_funcs(cond, out);
            collect_referenced_funcs(body, out);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_referenced_funcs(body, out);
            collect_referenced_funcs(handler, out);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_referenced_funcs(body, out);
            for h in handlers {
                collect_referenced_funcs(&h.body, out);
            }
            if let Some((_, r)) = ret {
                collect_referenced_funcs(r, out);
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
        | CoreExpr::MakeEffectWitness { .. } => {}
    }
}

pub(super) fn contains_eager_call_in_set(expr: &CoreExpr, targets: &BTreeSet<SymId>) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            targets.contains(func) || args.iter().any(|a| contains_eager_call_in_set(a, targets))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_eager_call_in_set(closure, targets)
                || args.iter().any(|a| contains_eager_call_in_set(a, targets))
        }
        CoreExpr::Let { value, body, .. } => {
            contains_eager_call_in_set(value, targets) || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::LetThunk {
            cycle_mode,
            value,
            body,
            ..
        } => {
            (!cycle_mode.is_blackhole() && contains_eager_call_in_set(value, targets))
                || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                !b.cycle_mode.is_blackhole() && contains_eager_call_in_set(&b.value, targets)
            }) || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_eager_call_in_set(body, targets) || contains_eager_call_in_set(cont, targets)
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Closure { captures: args, .. } => {
            args.iter().any(|a| contains_eager_call_in_set(a, targets))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_eager_call_in_set(cond, targets)
                || contains_eager_call_in_set(then_br, targets)
                || contains_eager_call_in_set(else_br, targets)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_eager_call_in_set(scrutinee, targets)
                || alts
                    .iter()
                    .any(|a| contains_eager_call_in_set(&a.body, targets))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_eager_call_in_set(d, targets))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_eager_call_in_set(e, targets)
        }
        CoreExpr::Throw(e) => contains_eager_call_in_set(e, targets),
        CoreExpr::While { cond, body } => {
            contains_eager_call_in_set(cond, targets) || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_eager_call_in_set(body, targets)
                || contains_eager_call_in_set(handler, targets)
        }
        _ => false,
    }
}

pub(super) fn has_non_tail_recursive_call(
    expr: &CoreExpr,
    scc_names: &BTreeSet<SymId>,
    in_tail_pos: bool,
) -> bool {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let effective_tail = in_tail_pos && *is_tail;
            (!effective_tail && scc_names.contains(func))
                || args
                    .iter()
                    .any(|a| contains_eager_call_in_set(a, scc_names))
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            let effective_tail = in_tail_pos && *is_tail;
            !effective_tail
                || contains_eager_call_in_set(closure, scc_names)
                || args
                    .iter()
                    .any(|a| contains_eager_call_in_set(a, scc_names))
        }
        CoreExpr::Let { value, body, .. } => {
            contains_eager_call_in_set(value, scc_names)
                || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::LetThunk {
            cycle_mode,
            value,
            body,
            ..
        } => {
            (!cycle_mode.is_blackhole() && contains_eager_call_in_set(value, scc_names))
                || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                !b.cycle_mode.is_blackhole() && contains_eager_call_in_set(&b.value, scc_names)
            }) || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::Assume { body, .. } => has_non_tail_recursive_call(body, scc_names, in_tail_pos),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_eager_call_in_set(cond, scc_names)
                || has_non_tail_recursive_call(then_br, scc_names, in_tail_pos)
                || has_non_tail_recursive_call(else_br, scc_names, in_tail_pos)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_eager_call_in_set(scrutinee, scc_names)
                || alts
                    .iter()
                    .any(|a| has_non_tail_recursive_call(&a.body, scc_names, in_tail_pos))
                || default
                    .as_ref()
                    .is_some_and(|d| has_non_tail_recursive_call(d, scc_names, in_tail_pos))
        }
        CoreExpr::Join { body, cont, .. } => {
            has_non_tail_recursive_call(body, scc_names, in_tail_pos)
                || has_non_tail_recursive_call(cont, scc_names, in_tail_pos)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| contains_eager_call_in_set(a, scc_names)),
        CoreExpr::Force(e) | CoreExpr::Resume(e) => contains_eager_call_in_set(e, scc_names),
        CoreExpr::Throw(e) => contains_eager_call_in_set(e, scc_names),
        CoreExpr::While { cond, body } => {
            contains_eager_call_in_set(cond, scc_names)
                || contains_eager_call_in_set(body, scc_names)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_eager_call_in_set(body, scc_names)
                || has_non_tail_recursive_call(handler, scc_names, in_tail_pos)
        }
        _ => false,
    }
}

pub(super) fn contains_join(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Join { .. } | CoreExpr::Jump { .. } => true,
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_join(value) || contains_join(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| contains_join(&b.value)) || contains_join(body)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => contains_join(cond) || contains_join(then_br) || contains_join(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_join(scrutinee)
                || alts.iter().any(|a| contains_join(&a.body))
                || default.as_ref().is_some_and(|d| contains_join(d))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_join(e)
        }
        CoreExpr::Throw(e) => contains_join(e),
        CoreExpr::While { cond, body } => contains_join(cond) || contains_join(body),
        CoreExpr::TryCatch { body, handler, .. } => contains_join(body) || contains_join(handler),
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. } => args.iter().any(contains_join),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_join(closure) || args.iter().any(contains_join)
        }
        _ => false,
    }
}

/// Turns join points into functions.
///
/// `nested` also lifts the join points inside handles, thunks, and call arguments, which the
/// lowering of effects needs and the CPS rewrite leaves alone.
pub(super) fn lift_joins_for_cps(
    expr: CoreExpr,
    syms: &mut SymTable,
    scope: &mut BTreeSet<SymId>,
    fresh: &mut usize,
    out_funcs: &mut Vec<CoreFunc>,
    nested: bool,
) -> CoreExpr {
    match expr {
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_scope = scope.clone();
            for &p in &params {
                j_scope.insert(p);
            }
            let lifted_body =
                lift_joins_for_cps(*body, syms, &mut j_scope, fresh, out_funcs, nested);

            let mut free = BTreeSet::new();
            collect_free_vars(&lifted_body, &mut free);
            for p in &params {
                free.remove(p);
            }
            let mut caps: Vec<SymId> = free.into_iter().filter(|v| scope.contains(v)).collect();
            caps.sort_by_key(|&id| syms.resolve(id));

            let fn_name = format!("__tr_join_{}", *fresh);
            let fn_sym = syms.intern(&fn_name);
            *fresh += 1;
            let mut fn_params: Vec<String> =
                caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
            fn_params.extend(params.iter().map(|&id| syms.resolve(id).to_owned()));
            let fn_param_types = vec![ValType::Unknown; fn_params.len()];
            out_funcs.push(CoreFunc {
                name: fn_name,
                is_pub: false,
                params: fn_params,
                param_types: fn_param_types,
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&lifted_body),
                body: lifted_body,
            });

            // A jump passes the captured variables by name, so give a second name to those that
            // `cont` binds again.
            let bound = bound_names(&cont);
            let mut aliases = Vec::new();
            let args: Vec<SymId> = caps
                .iter()
                .map(|&cap| {
                    if !bound.contains(&cap) {
                        return cap;
                    }
                    let alias = syms.intern_owned(format!("{}__jc{}", syms.resolve(cap), *fresh));
                    *fresh += 1;
                    aliases.push((alias, cap));
                    alias
                })
                .collect();
            // Rewrite the jumps before lifting the joins inside `cont`: the body of an inner join
            // may jump here, and lifting moves that body out of `cont`.
            let cont = rewrite_jump_to_app(*cont, name, fn_sym, &args);
            let cont = aliases
                .into_iter()
                .fold(cont, |body, (alias, cap)| CoreExpr::Let {
                    name: alias,
                    value: Box::new(CoreExpr::Var(cap)),
                    body: Box::new(body),
                    purity: Purity::TotalPure,
                });
            lift_joins_for_cps(cont, syms, scope, fresh, out_funcs, nested)
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let v = lift_joins_for_cps(*value, syms, scope, fresh, out_funcs, nested);
            let inserted = scope.insert(name);
            let b = lift_joins_for_cps(*body, syms, scope, fresh, out_funcs, nested);
            if inserted {
                scope.remove(&name);
            }
            CoreExpr::Let {
                name,
                value: Box::new(v),
                body: Box::new(b),
                purity,
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => CoreExpr::If {
            cond: Box::new(lift_joins_for_cps(
                *cond, syms, scope, fresh, out_funcs, nested,
            )),
            then_br: Box::new(lift_joins_for_cps(
                *then_br, syms, scope, fresh, out_funcs, nested,
            )),
            else_br: Box::new(lift_joins_for_cps(
                *else_br, syms, scope, fresh, out_funcs, nested,
            )),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s = lift_joins_for_cps(*scrutinee, syms, scope, fresh, out_funcs, nested);
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let mut ascope = scope.clone();
                    for &b in &a.bindings {
                        ascope.insert(b);
                    }
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: lift_joins_for_cps(
                            a.body,
                            syms,
                            &mut ascope,
                            fresh,
                            out_funcs,
                            nested,
                        ),
                    }
                })
                .collect();
            let new_def = default.map(|d| {
                Box::new(lift_joins_for_cps(
                    *d, syms, scope, fresh, out_funcs, nested,
                ))
            });
            CoreExpr::Case {
                scrutinee: Box::new(s),
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(lift_joins_for_cps(
                *body, syms, scope, fresh, out_funcs, nested,
            )),
        },
        other if !nested => other,
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let body = Box::new(lift_joins_for_cps(
                *body, syms, scope, fresh, out_funcs, nested,
            ));
            let handlers = handlers
                .into_iter()
                .map(|mut h| {
                    let mut inner = scope.clone();
                    inner.extend(h.params.iter().copied());
                    h.body = lift_joins_for_cps(h.body, syms, &mut inner, fresh, out_funcs, nested);
                    h
                })
                .collect();
            let ret = ret.map(|(v, r)| {
                let mut inner = scope.clone();
                inner.insert(v);
                (
                    v,
                    Box::new(lift_joins_for_cps(
                        *r, syms, &mut inner, fresh, out_funcs, nested,
                    )),
                )
            });
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            }
        }
        CoreExpr::LetThunk { name, .. } => {
            let mut inner = scope.clone();
            inner.insert(name);
            map_expr_children(expr, &mut |c| {
                lift_joins_for_cps(c, syms, &mut inner, fresh, out_funcs, nested)
            })
        }
        CoreExpr::LetRec { ref bindings, .. } => {
            let mut inner = scope.clone();
            inner.extend(bindings.iter().map(|b| b.name));
            map_expr_children(expr, &mut |c| {
                lift_joins_for_cps(c, syms, &mut inner, fresh, out_funcs, nested)
            })
        }
        CoreExpr::TryCatch { catch_var, .. } => {
            let mut inner = scope.clone();
            inner.insert(catch_var);
            map_expr_children(expr, &mut |c| {
                lift_joins_for_cps(c, syms, &mut inner, fresh, out_funcs, nested)
            })
        }
        other => map_expr_children(other, &mut |c| {
            lift_joins_for_cps(c, syms, scope, fresh, out_funcs, nested)
        }),
    }
}

/// Every variable that some binder inside `expr` introduces.
fn bound_names(expr: &CoreExpr) -> BTreeSet<SymId> {
    let mut out = BTreeSet::new();
    walk_exprs(expr, &mut |e| match e {
        CoreExpr::Let { name, .. } | CoreExpr::LetThunk { name, .. } => {
            out.insert(*name);
        }
        CoreExpr::LetRec { bindings, .. } => out.extend(bindings.iter().map(|b| b.name)),
        CoreExpr::Join { params, .. } => out.extend(params),
        CoreExpr::Case { alts, .. } => {
            out.extend(alts.iter().flat_map(|a| a.bindings.iter().copied()));
        }
        CoreExpr::TryCatch { catch_var, .. } => {
            out.insert(*catch_var);
        }
        CoreExpr::Handle { handlers, ret, .. } => {
            out.extend(handlers.iter().flat_map(|h| h.params.iter().copied()));
            out.extend(ret.iter().map(|(v, _)| *v));
        }
        _ => {}
    });
    out
}

/// Turns the jumps to `join_name` into calls of `fn_sym`. An inner join of the same name hides
/// `join_name`, so the rewrite stops there.
pub(super) fn rewrite_jump_to_app(
    expr: CoreExpr,
    join_name: SymId,
    fn_sym: SymId,
    caps: &[SymId],
) -> CoreExpr {
    match expr {
        CoreExpr::Join { name, .. } if name == join_name => expr,
        CoreExpr::Jump { name, args } if name == join_name => CoreExpr::App {
            func: fn_sym,
            args: caps
                .iter()
                .copied()
                .map(CoreExpr::Var)
                .chain(
                    args.into_iter()
                        .map(|a| rewrite_jump_to_app(a, join_name, fn_sym, caps)),
                )
                .collect(),
            is_tail: true,
        },
        other => map_expr_children(other, &mut |e| {
            rewrite_jump_to_app(e, join_name, fn_sym, caps)
        }),
    }
}

pub(super) fn expr_needs_cps(expr: &CoreExpr, cps_targets: &BTreeSet<SymId>) -> bool {
    contains_eager_call_in_set(expr, cps_targets) || contains_non_tail_closure(expr)
}

pub(super) fn contains_non_tail_closure(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            !is_tail
                || contains_non_tail_closure(closure)
                || args.iter().any(contains_non_tail_closure)
        }
        CoreExpr::Let { value, body, .. } => {
            contains_non_tail_closure(value) || contains_non_tail_closure(body)
        }
        CoreExpr::LetThunk {
            cycle_mode,
            value,
            body,
            ..
        } => {
            (!cycle_mode.is_blackhole() && contains_non_tail_closure(value))
                || contains_non_tail_closure(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| !b.cycle_mode.is_blackhole() && contains_non_tail_closure(&b.value))
                || contains_non_tail_closure(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. } => args.iter().any(contains_non_tail_closure),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_non_tail_closure(cond)
                || contains_non_tail_closure(then_br)
                || contains_non_tail_closure(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_non_tail_closure(scrutinee)
                || alts.iter().any(|a| contains_non_tail_closure(&a.body))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_non_tail_closure(d))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_non_tail_closure(e)
        }
        CoreExpr::Throw(e) => contains_non_tail_closure(e),
        CoreExpr::While { cond, body } => {
            contains_non_tail_closure(cond) || contains_non_tail_closure(body)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_non_tail_closure(body) || contains_non_tail_closure(handler)
        }
        _ => false,
    }
}

pub(super) fn cps_transform_expr(
    expr: CoreExpr,
    k_var: SymId,
    syms: &mut SymTable,
    cps_targets: &BTreeSet<SymId>,
    known_top_fns: &BTreeSet<SymId>,
    fresh: &mut usize,
    lifted_conts: &mut Vec<CoreFunc>,
) -> CoreExpr {
    if !expr_needs_cps(&expr, cps_targets) {
        return CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(k_var)),
            args: vec![expr],
            is_tail: true,
        };
    }

    match expr {
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(cps_transform_expr(
                *body,
                k_var,
                syms,
                cps_targets,
                known_top_fns,
                fresh,
                lifted_conts,
            )),
        },
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if !expr_needs_cps(&value, cps_targets) {
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(cps_transform_expr(
                        *body,
                        k_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity,
                }
            } else {
                let k_next = make_cps_cont(
                    name,
                    *body,
                    k_var,
                    syms,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = syms.intern_owned(format!("__tramp_kn_{}", *fresh));
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var,
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *value,
                        k_next_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            if cycle_mode.is_blackhole() || !expr_needs_cps(&value, cps_targets) {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body: Box::new(cps_transform_expr(
                        *body,
                        k_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                }
            } else {
                let k_next = make_cps_cont(
                    name,
                    *body,
                    k_var,
                    syms,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = syms.intern_owned(format!("__tramp_kn_{}", *fresh));
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var,
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *value,
                        k_next_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings,
            body: Box::new(cps_transform_expr(
                *body,
                k_var,
                syms,
                cps_targets,
                known_top_fns,
                fresh,
                lifted_conts,
            )),
        },
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if !expr_needs_cps(&cond, cps_targets) {
                CoreExpr::If {
                    cond,
                    then_br: Box::new(cps_transform_expr(
                        *then_br,
                        k_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    else_br: Box::new(cps_transform_expr(
                        *else_br,
                        k_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                }
            } else {
                let hole = syms.intern_owned(format!("__tramp_h_{}", *fresh));
                *fresh += 1;
                let k_next = make_cps_cont(
                    hole,
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::Var(hole)),
                        then_br,
                        else_br,
                    },
                    k_var,
                    syms,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = syms.intern_owned(format!("__tramp_kn_{}", *fresh));
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var,
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *cond,
                        k_next_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if !expr_needs_cps(&scrutinee, cps_targets) {
                let new_alts = alts
                    .into_iter()
                    .map(|a| CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: cps_transform_expr(
                            a.body,
                            k_var,
                            syms,
                            cps_targets,
                            known_top_fns,
                            fresh,
                            lifted_conts,
                        ),
                    })
                    .collect();
                let new_def = default.map(|d| {
                    Box::new(cps_transform_expr(
                        *d,
                        k_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    ))
                });
                CoreExpr::Case {
                    scrutinee,
                    alts: new_alts,
                    default: new_def,
                }
            } else {
                let hole = syms.intern_owned(format!("__tramp_h_{}", *fresh));
                *fresh += 1;
                let k_next = make_cps_cont(
                    hole,
                    CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(hole)),
                        alts,
                        default,
                    },
                    k_var,
                    syms,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = syms.intern_owned(format!("__tramp_kn_{}", *fresh));
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var,
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *scrutinee,
                        k_next_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail: _,
        } if cps_targets.contains(&func)
            && !args.iter().any(|a| expr_needs_cps(a, cps_targets)) =>
        {
            let mut cps_args = args;
            cps_args.push(CoreExpr::Var(k_var));
            let cps_sym = syms.intern_owned(format!("{}__1cps", syms.resolve(func)));
            CoreExpr::App {
                func: cps_sym,
                args: cps_args,
                is_tail: true,
            }
        }
        CoreExpr::Throw(inner) => {
            if !expr_needs_cps(&inner, cps_targets) {
                CoreExpr::Throw(inner)
            } else {
                let hole = syms.intern_owned(format!("__tramp_h_{}", *fresh));
                *fresh += 1;
                let k_next = make_cps_cont(
                    hole,
                    CoreExpr::Throw(Box::new(CoreExpr::Var(hole))),
                    k_var,
                    syms,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = syms.intern_owned(format!("__tramp_kn_{}", *fresh));
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var,
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *inner,
                        k_next_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail: _,
        } if !expr_needs_cps(&closure, cps_targets)
            && !args.iter().any(|a| expr_needs_cps(a, cps_targets)) =>
        {
            // Non-tail CallClosure evaluated here, then pass result into k_var.
            let hole = syms.intern_owned(format!("__tramp_h_{}", *fresh));
            *fresh += 1;
            CoreExpr::Let {
                name: hole,
                value: Box::new(CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail: false,
                }),
                body: Box::new(CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(k_var)),
                    args: vec![CoreExpr::Var(hole)],
                    is_tail: true,
                }),
                purity: Purity::PartialPure,
            }
        }
        other => {
            let hole = syms.intern_owned(format!("__tramp_h_{}", *fresh));
            *fresh += 1;
            match split_first_cps_expr(other, hole, cps_targets) {
                Ok((first_sub, residual)) => {
                    let k_next = make_cps_cont(
                        hole,
                        residual,
                        k_var,
                        syms,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    );
                    let k_next_var = syms.intern_owned(format!("__tramp_kn_{}", *fresh));
                    *fresh += 1;
                    CoreExpr::Let {
                        name: k_next_var,
                        value: Box::new(k_next),
                        body: Box::new(cps_transform_expr(
                            first_sub,
                            k_next_var,
                            syms,
                            cps_targets,
                            known_top_fns,
                            fresh,
                            lifted_conts,
                        )),
                        purity: Purity::TotalPure,
                    }
                }
                Err(unsplit) => CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(k_var)),
                    args: vec![unsplit],
                    is_tail: true,
                },
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make_cps_cont(
    hole_var: SymId,
    residual: CoreExpr,
    outer_k: SymId,
    syms: &mut SymTable,
    cps_targets: &BTreeSet<SymId>,
    known_top_fns: &BTreeSet<SymId>,
    fresh: &mut usize,
    lifted_conts: &mut Vec<CoreFunc>,
) -> CoreExpr {
    let cont_body = cps_transform_expr(
        residual,
        outer_k,
        syms,
        cps_targets,
        known_top_fns,
        fresh,
        lifted_conts,
    );
    let mut fv = BTreeSet::new();
    collect_free_vars(&cont_body, &mut fv);
    fv.remove(&hole_var);
    let mut caps: Vec<SymId> = fv
        .into_iter()
        .filter(|v| !known_top_fns.contains(v))
        .collect();
    caps.sort_by_key(|&id| syms.resolve(id));

    let cont_fn_name = format!("__tramp_k_{}", *fresh);
    let cont_fn_sym = syms.intern(&cont_fn_name);
    *fresh += 1;

    let mut params: Vec<String> = caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
    params.push(syms.resolve(hole_var).to_owned());
    let param_types = vec![ValType::Unknown; params.len()];
    lifted_conts.push(CoreFunc {
        name: cont_fn_name,
        is_pub: false,
        params,
        param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&cont_body),
        body: cont_body,
    });
    CoreExpr::Closure {
        func: cont_fn_sym,
        captures: caps.into_iter().map(CoreExpr::Var).collect(),
    }
}

pub(super) fn split_first_cps_expr(
    expr: CoreExpr,
    hole_var: SymId,
    cps_targets: &BTreeSet<SymId>,
) -> Result<(CoreExpr, CoreExpr), CoreExpr> {
    match expr {
        CoreExpr::Prim { op, kind, mut args } => {
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let hole = variable_for_operand(&args[i], hole_var);
                let sub = std::mem::replace(&mut args[i], hole);
                return Ok((sub, CoreExpr::Prim { op, kind, args }));
            }
            Err(CoreExpr::Prim { op, kind, args })
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            mut fields,
        } => {
            if let Some(i) = fields.iter().position(|f| expr_needs_cps(f, cps_targets)) {
                let sub = std::mem::replace(&mut fields[i], CoreExpr::Var(hole_var));
                return Ok((
                    sub,
                    CoreExpr::MakeCon {
                        tag,
                        ctor_name,
                        fields,
                    },
                ));
            }
            Err(CoreExpr::MakeCon {
                tag,
                ctor_name,
                fields,
            })
        }
        CoreExpr::BuiltinCall { name, mut args } => {
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var));
                return Ok((sub, CoreExpr::BuiltinCall { name, args }));
            }
            Err(CoreExpr::BuiltinCall { name, args })
        }
        CoreExpr::Closure { func, mut captures } => {
            if let Some(i) = captures.iter().position(|c| expr_needs_cps(c, cps_targets)) {
                let sub = std::mem::replace(&mut captures[i], CoreExpr::Var(hole_var));
                return Ok((sub, CoreExpr::Closure { func, captures }));
            }
            Err(CoreExpr::Closure { func, captures })
        }
        CoreExpr::App {
            func,
            mut args,
            is_tail,
        } => {
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var));
                return Ok((
                    sub,
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    },
                ));
            }
            Err(CoreExpr::App {
                func,
                args,
                is_tail,
            })
        }
        CoreExpr::CallClosure {
            closure,
            mut args,
            is_tail,
        } => {
            if expr_needs_cps(&closure, cps_targets) {
                return Ok((
                    *closure,
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(hole_var)),
                        args,
                        is_tail,
                    },
                ));
            }
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var));
                return Ok((
                    sub,
                    CoreExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    },
                ));
            }
            Err(CoreExpr::CallClosure {
                closure,
                args,
                is_tail,
            })
        }
        CoreExpr::Force(inner) => {
            if expr_needs_cps(&inner, cps_targets) {
                Ok((*inner, CoreExpr::Force(Box::new(CoreExpr::Var(hole_var)))))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Throw(inner) => {
            if expr_needs_cps(&inner, cps_targets) {
                Ok((*inner, CoreExpr::Throw(Box::new(CoreExpr::Var(hole_var)))))
            } else {
                Err(CoreExpr::Throw(inner))
            }
        }
        other => Err(other),
    }
}
