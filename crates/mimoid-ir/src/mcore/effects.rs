use super::*;

pub(super) const TAG_EFF_DONE: u32 = 0x4546_444E;
pub(super) const TAG_EFF_YIELD: u32 = 0x4546_594C;
pub(super) const TAG_EFF_ARGS: u32 = 0x4546_4152;
pub const TAG_EVIDENCE_VEC: u32 = 0x4556_5643;

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) struct EvidenceSlot {
    op_name: String,
    slot_index: usize,
    is_tail_resumptive: bool,
}

pub(super) struct EffectProgramInfo {
    fn_syms: SymTable,
    eff_ops: Vec<BTreeSet<String>>,
    tr_op_arities: BTreeMap<String, usize>,
    tail_resumptive_funcs: BitSet,
    bounce_funcs: BitSet,
    op_ids: BTreeMap<String, i64>,
    fn_bounce_closures: BitSet,
    evidence_slots: Vec<EvidenceSlot>,
    op_to_slot: BTreeMap<String, usize>,
}

impl EffectProgramInfo {
    #[inline]
    fn is_tr(&self, name: &str) -> bool {
        self.fn_syms
            .get(name)
            .is_some_and(|id| self.tail_resumptive_funcs.contains(id.as_usize()))
    }

    #[inline]
    fn is_bounce(&self, name: &str) -> bool {
        self.fn_syms
            .get(name)
            .is_some_and(|id| self.bounce_funcs.contains(id.as_usize()))
    }

    #[inline]
    fn has_bounce_closures(&self, name: &str) -> bool {
        self.fn_syms
            .get(name)
            .is_some_and(|id| self.fn_bounce_closures.contains(id.as_usize()))
    }

    #[inline]
    fn ops(&self, name: &str) -> Option<&BTreeSet<String>> {
        self.fn_syms.get(name).and_then(|id| {
            let s = &self.eff_ops[id.as_usize()];
            if s.is_empty() { None } else { Some(s) }
        })
    }
}

/// Returns `true` if any function body in `program` contains a `CoreExpr::Handle`.
#[must_use]
pub fn program_has_effects(program: &CoreProgram) -> bool {
    let mut stack: Vec<&CoreExpr> = Vec::with_capacity(64);
    for f in &program.funcs {
        stack.clear();
        stack.push(&f.body);
        while let Some(expr) = stack.pop() {
            match expr {
                CoreExpr::Handle { .. } => return true,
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
                | CoreExpr::Throw(e)
                | CoreExpr::Assume { body: e, .. } => stack.push(e),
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
                CoreExpr::RecordGet { record, .. } => stack.push(record),
                CoreExpr::RecordSet { record, value, .. } => {
                    stack.push(record);
                    stack.push(value);
                }
                CoreExpr::Prim { args, .. }
                | CoreExpr::App { args, .. }
                | CoreExpr::BuiltinCall { args, .. }
                | CoreExpr::MakeCon { fields: args, .. }
                | CoreExpr::Closure { captures: args, .. }
                | CoreExpr::HostCall { args, .. }
                | CoreExpr::Perform { args, .. }
                | CoreExpr::Jump { args, .. } => stack.extend(args),
                CoreExpr::CallClosure { closure, args, .. } => {
                    stack.push(closure);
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
                    for a in alts {
                        stack.push(&a.body);
                    }
                    if let Some(d) = default {
                        stack.push(d);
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
                | CoreExpr::Erased => {}
            }
        }
    }
    false
}

pub(super) fn lower_algebraic_effects(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) {
    if !program_has_effects(program) {
        return;
    }
    let info = analyze_program_effects(program);
    let mut lifted = Vec::new();
    let mut top_fns: BTreeSet<String> = program.funcs.iter().map(|f| f.name.clone()).collect();

    if !info.tail_resumptive_funcs.is_empty() {
        lower_tail_resumptive_cross_fn(program, &info, fresh, &mut lifted, &mut top_fns, stats);
    }

    let mut needs_eff_runtime = !info.bounce_funcs.is_empty();
    let mut bounce_returning_funcs: BTreeSet<String> = info
        .bounce_funcs
        .iter()
        .map(|id| info.fn_syms.resolve(SymId(id as u32)).to_owned())
        .collect();
    let mut handle_dispatch_funcs = BTreeSet::new();
    let mut func_ops: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (idx, ops) in info.eff_ops.iter().enumerate() {
        if !ops.is_empty() {
            func_ops.insert(
                info.fn_syms.resolve(SymId(idx as u32)).to_owned(),
                ops.clone(),
            );
        }
    }

    for func in &mut program.funcs {
        let in_bounce_fn = info.is_bounce(&func.name);
        let fn_has_bounce_closures = info.has_bounce_closures(&func.name);
        if !info.bounce_funcs.is_empty() {
            let allowed = info.ops(&func.name).cloned().unwrap_or_default();
            func.body = mark_uncaught_effect_calls(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &allowed,
                &info,
            );
        }
        let mut used_bounce = false;
        let outer_ops = BTreeSet::new();
        func.body = lower_handles_in_expr(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &info,
            in_bounce_fn,
            fn_has_bounce_closures,
            &outer_ops,
            &mut func_ops,
            fresh,
            &mut lifted,
            &mut top_fns,
            &mut bounce_returning_funcs,
            &mut handle_dispatch_funcs,
            &mut used_bounce,
            stats,
        );
        if used_bounce {
            needs_eff_runtime = true;
        }
    }

    if needs_eff_runtime {
        ensure_eff_runtime_helpers(&mut lifted, &mut program.ctors);
        for f in &lifted {
            top_fns.insert(f.name.clone());
        }
        let mut transformed_lifted = Vec::new();
        for func in &mut program.funcs {
            if info.is_bounce(&func.name) {
                func.ret_type = ValType::HeapPtr;
                let mut bctx = BounceCtx {
                    bounce_funcs: &mut bounce_returning_funcs,
                    handle_dispatch_funcs: &handle_dispatch_funcs,
                    op_ids: &info.op_ids,
                    has_bounce_closures: info.has_bounce_closures(&func.name),
                    top_fns: &mut top_fns,
                };
                func.body = bounce_transform_expr(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &mut bctx,
                    fresh,
                    &mut transformed_lifted,
                );
            }
        }
        lifted.extend(transformed_lifted);
    }

    program.funcs.extend(lifted);
}

pub(super) fn is_single_shot_tr_handler(h: &CoreHandler) -> bool {
    h.kind == HandlerKind::TailResumptive && matches!(h.body, CoreExpr::Resume(_))
}

pub(super) fn is_valid_single_shot_handle(handlers: &[CoreHandler]) -> bool {
    !handlers.iter().any(|h| count_resumes(&h.body) > 1)
}

pub(super) fn is_scalar_non_closure_expr(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => true,
        CoreExpr::Prim { op, .. } => !matches!(op, PrimOp::ArrayGet | PrimOp::RefGet),
        _ => false,
    }
}

pub(super) fn collect_local_closure_flow(
    expr: &CoreExpr,
    var_clo: &mut BTreeMap<String, String>,
    non_callee_vars: &mut BTreeSet<String>,
    bare_escaping: &mut BTreeSet<String>,
    all_local: &mut BTreeSet<String>,
) {
    match expr {
        CoreExpr::Closure { func, captures } => {
            all_local.insert(func.clone());
            bare_escaping.insert(func.clone());
            for c in captures {
                collect_local_closure_flow(c, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Var(v) => {
            non_callee_vars.insert(v.clone());
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            match closure.as_ref() {
                CoreExpr::Var(_) => {}
                CoreExpr::Closure { func, captures } => {
                    all_local.insert(func.clone());
                    for c in captures {
                        collect_local_closure_flow(
                            c,
                            var_clo,
                            non_callee_vars,
                            bare_escaping,
                            all_local,
                        );
                    }
                }
                other => collect_local_closure_flow(
                    other,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                ),
            }
            for a in args {
                collect_local_closure_flow(a, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            if let CoreExpr::Closure { func, captures } = value.as_ref() {
                all_local.insert(func.clone());
                var_clo.insert(name.clone(), func.clone());
                for c in captures {
                    collect_local_closure_flow(
                        c,
                        var_clo,
                        non_callee_vars,
                        bare_escaping,
                        all_local,
                    );
                }
            } else {
                collect_local_closure_flow(
                    value,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                );
            }
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_local_closure_flow(value, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                if let CoreExpr::Closure { func, captures } = &b.value {
                    all_local.insert(func.clone());
                    var_clo.insert(b.name.clone(), func.clone());
                    for c in captures {
                        collect_local_closure_flow(
                            c,
                            var_clo,
                            non_callee_vars,
                            bare_escaping,
                            all_local,
                        );
                    }
                } else {
                    collect_local_closure_flow(
                        &b.value,
                        var_clo,
                        non_callee_vars,
                        bare_escaping,
                        all_local,
                    );
                }
            }
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::App { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_local_closure_flow(a, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_local_closure_flow(cond, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(then_br, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(else_br, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_local_closure_flow(
                scrutinee,
                var_clo,
                non_callee_vars,
                bare_escaping,
                all_local,
            );
            for a in alts {
                collect_local_closure_flow(
                    &a.body,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                );
            }
            if let Some(d) = default {
                collect_local_closure_flow(d, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::While { cond, body } => {
            collect_local_closure_flow(cond, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(handler, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
            for h in handlers {
                collect_local_closure_flow(
                    &h.body,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                );
            }
            if let Some((_, r)) = ret {
                collect_local_closure_flow(r, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => {
            collect_local_closure_flow(e, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        _ => {}
    }
}

pub(super) fn build_closure_call_edge(
    callee: &str,
    args: &[CoreExpr],
    fn_syms: &SymTable,
) -> Option<ClosureCallEdge> {
    let cid = fn_syms.get(callee)?.as_usize();
    let mut direct_clos = Vec::new();
    let mut has_opaque_arg = false;
    for a in args {
        if let CoreExpr::Closure { func, .. } = a {
            if let Some(tid) = fn_syms.get(func) {
                direct_clos.push(tid.as_usize());
            }
        } else if !is_scalar_non_closure_expr(a) {
            has_opaque_arg = true;
        }
    }
    Some(ClosureCallEdge {
        cid,
        direct_clos,
        has_opaque_arg,
    })
}

pub(super) fn collect_call_edges_for_closures(
    expr: &CoreExpr,
    fn_syms: &SymTable,
    edges: &mut Vec<ClosureCallEdge>,
) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            if let Some(edge) = build_closure_call_edge(func, args, fn_syms) {
                edges.push(edge);
            }
            for a in args {
                collect_call_edges_for_closures(a, fn_syms, edges);
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(edge) = build_closure_call_edge(func, captures, fn_syms) {
                edges.push(edge);
            }
            for c in captures {
                collect_call_edges_for_closures(c, fn_syms, edges);
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_call_edges_for_closures(value, fn_syms, edges);
            collect_call_edges_for_closures(body, fn_syms, edges);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_call_edges_for_closures(&b.value, fn_syms, edges);
            }
            collect_call_edges_for_closures(body, fn_syms, edges);
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => collect_call_edges_for_closures(e, fn_syms, edges),
        CoreExpr::While { cond, body } => {
            collect_call_edges_for_closures(cond, fn_syms, edges);
            collect_call_edges_for_closures(body, fn_syms, edges);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_call_edges_for_closures(body, fn_syms, edges);
            collect_call_edges_for_closures(handler, fn_syms, edges);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_call_edges_for_closures(a, fn_syms, edges);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_call_edges_for_closures(closure, fn_syms, edges);
            for a in args {
                collect_call_edges_for_closures(a, fn_syms, edges);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_call_edges_for_closures(cond, fn_syms, edges);
            collect_call_edges_for_closures(then_br, fn_syms, edges);
            collect_call_edges_for_closures(else_br, fn_syms, edges);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_call_edges_for_closures(scrutinee, fn_syms, edges);
            for a in alts {
                collect_call_edges_for_closures(&a.body, fn_syms, edges);
            }
            if let Some(d) = default {
                collect_call_edges_for_closures(d, fn_syms, edges);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_call_edges_for_closures(body, fn_syms, edges);
            for h in handlers {
                collect_call_edges_for_closures(&h.body, fn_syms, edges);
            }
            if let Some((_, r)) = ret {
                collect_call_edges_for_closures(r, fn_syms, edges);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
pub(super) struct ClosureCallEdge {
    pub(super) cid: usize,
    pub(super) direct_clos: Vec<usize>,
    pub(super) has_opaque_arg: bool,
}

pub(super) fn compute_fn_closure_targets(program: &CoreProgram, fn_syms: &SymTable) -> Vec<BitSet> {
    compute_fn_closure_targets_with_metrics(program, fn_syms).0
}

pub(super) fn compute_fn_closure_targets_with_metrics(
    program: &CoreProgram,
    fn_syms: &SymTable,
) -> (Vec<BitSet>, usize, usize) {
    let n = fn_syms.len();
    let mut env_closures = vec![BitSet::with_bits(n); n];
    let mut flow_closures = vec![BitSet::with_bits(n); n];
    let mut ret_closures = vec![BitSet::with_bits(n); n];
    let mut fn_calls: Vec<Vec<ClosureCallEdge>> = vec![Vec::new(); n];
    let mut body_can_return_closure = vec![false; n];

    for f in &program.funcs {
        let fid = fn_syms.get(&f.name).expect("interned").as_usize();
        body_can_return_closure[fid] = !is_scalar_non_closure_expr(&f.body);

        let mut var_clo = BTreeMap::new();
        let mut non_callee_vars = BTreeSet::new();
        let mut bare_escaping = BTreeSet::new();
        let mut all_local = BTreeSet::new();
        collect_local_closure_flow(
            &f.body,
            &mut var_clo,
            &mut non_callee_vars,
            &mut bare_escaping,
            &mut all_local,
        );
        let mut escaping = bare_escaping;
        for (v, t) in var_clo {
            if non_callee_vars.contains(&v) {
                escaping.insert(t);
            }
        }
        for t in &all_local {
            if let Some(tid) = fn_syms.get(t) {
                env_closures[fid].insert(tid.as_usize());
            }
        }
        for t in &escaping {
            if let Some(tid) = fn_syms.get(t) {
                flow_closures[fid].insert(tid.as_usize());
                ret_closures[fid].insert(tid.as_usize());
            }
        }

        let mut edges = Vec::new();
        collect_call_edges_for_closures(&f.body, fn_syms, &mut edges);
        fn_calls[fid] = edges;
    }

    let mut callers_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (fid, calls) in fn_calls.iter().enumerate() {
        for edge in calls {
            if callers_of[edge.cid].last() != Some(&fid) {
                callers_of[edge.cid].push(fid);
            }
        }
    }

    let mut ret_dependents: Vec<BitSet> = vec![BitSet::new(); n];
    let mut queue = VecDeque::new();
    let mut in_queue = BitSet::with_bits(n);
    let enqueue = |node: usize, queue: &mut VecDeque<usize>, in_queue: &mut BitSet| {
        if in_queue.insert(node) {
            queue.push_back(node);
        }
    };

    for fid in 0..n {
        if !fn_calls[fid].is_empty()
            || !env_closures[fid].is_empty()
            || !flow_closures[fid].is_empty()
            || !ret_closures[fid].is_empty()
        {
            enqueue(fid, &mut queue, &mut in_queue);
        }
    }

    let mut tmp_set = BitSet::with_bits(n);
    let mut t_ret_union = BitSet::with_bits(n);
    let mut pops = 0usize;
    let mut t_ret_union_merges = 0usize;

    while let Some(fid) = queue.pop_front() {
        in_queue.remove(fid);
        pops += 1;

        let mut fid_env_or_flow_changed = false;
        let mut fid_ret_changed = false;
        let caller_flow_nonempty = !flow_closures[fid].is_empty();

        for edge in &fn_calls[fid] {
            let cid = edge.cid;
            let mut cid_changed = false;
            for &tid in &edge.direct_clos {
                cid_changed |= env_closures[cid].insert(tid);
                cid_changed |= flow_closures[cid].insert(tid);
            }
            if edge.has_opaque_arg && caller_flow_nonempty {
                tmp_set.copy_from(&flow_closures[fid]);
                cid_changed |= env_closures[cid].union_with(&tmp_set);
                cid_changed |= flow_closures[cid].union_with(&tmp_set);
            }
            if cid_changed {
                enqueue(cid, &mut queue, &mut in_queue);
            }
            if !ret_closures[cid].is_empty() {
                tmp_set.copy_from(&ret_closures[cid]);
                fid_env_or_flow_changed |= env_closures[fid].union_with(&tmp_set);
                fid_env_or_flow_changed |= flow_closures[fid].union_with(&tmp_set);
                if body_can_return_closure[fid] {
                    fid_ret_changed |= ret_closures[fid].union_with(&tmp_set);
                }
            }
        }

        if !env_closures[fid].is_empty() {
            let mut has_non_empty_ret = false;
            for tid in env_closures[fid].iter() {
                ret_dependents[tid].insert(fid);
                if !ret_closures[tid].is_empty() {
                    if !has_non_empty_ret {
                        t_ret_union.clear();
                        has_non_empty_ret = true;
                    }
                    t_ret_union.union_with(&ret_closures[tid]);
                }
            }
            if has_non_empty_ret {
                t_ret_union_merges += 1;
                fid_env_or_flow_changed |= env_closures[fid].union_with(&t_ret_union);
                fid_env_or_flow_changed |= flow_closures[fid].union_with(&t_ret_union);
            }
        }

        if fid_env_or_flow_changed || fid_ret_changed {
            enqueue(fid, &mut queue, &mut in_queue);
        }
        if fid_ret_changed {
            for &caller in &callers_of[fid] {
                enqueue(caller, &mut queue, &mut in_queue);
            }
            for dep in ret_dependents[fid].iter() {
                enqueue(dep, &mut queue, &mut in_queue);
            }
        }
    }

    (env_closures, pops, t_ret_union_merges)
}

pub(super) struct EffectSetTable {
    op_syms: SymTable,
    can_perform: Vec<BitSet>, // fid -> BitSet<OpId>
    reachable: Vec<BitSet>,   // fid -> BitSet<OpId>
    eff_ops: Vec<BitSet>,     // fid -> BitSet<OpId>
}

impl EffectSetTable {
    fn new(n_funcs: usize) -> Self {
        Self {
            op_syms: SymTable::new(),
            can_perform: vec![BitSet::new(); n_funcs],
            reachable: vec![BitSet::new(); n_funcs],
            eff_ops: vec![BitSet::new(); n_funcs],
        }
    }

    #[inline]
    fn bitset_to_names(&self, bs: &BitSet) -> BTreeSet<String> {
        bs.iter()
            .map(|id| self.op_syms.resolve(SymId(id as u32)).to_owned())
            .collect()
    }
}

pub(super) fn intern_all_effect_ops(program: &CoreProgram, op_syms: &mut SymTable) {
    let mut stack: Vec<&CoreExpr> = Vec::with_capacity(64);
    for f in &program.funcs {
        stack.push(&f.body);
        while let Some(expr) = stack.pop() {
            match expr {
                CoreExpr::Perform { op, args, .. } => {
                    op_syms.intern(op);
                    stack.extend(args);
                }
                CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    stack.push(body);
                    for h in handlers {
                        op_syms.intern(&h.op);
                        stack.push(&h.body);
                    }
                    if let Some((_, r)) = ret {
                        stack.push(r);
                    }
                }
                CoreExpr::Let { value, body, .. }
                | CoreExpr::LetThunk { value, body, .. }
                | CoreExpr::Join {
                    body, cont: value, ..
                }
                | CoreExpr::While { cond: value, body }
                | CoreExpr::TryCatch {
                    body: value,
                    handler: body,
                    ..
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
                | CoreExpr::Throw(e)
                | CoreExpr::Assume { body: e, .. }
                | CoreExpr::RecordGet { record: e, .. } => stack.push(e),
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
                | CoreExpr::App { args, .. }
                | CoreExpr::BuiltinCall { args, .. }
                | CoreExpr::MakeCon { fields: args, .. }
                | CoreExpr::Closure { captures: args, .. }
                | CoreExpr::HostCall { args, .. }
                | CoreExpr::Jump { args, .. } => stack.extend(args),
                CoreExpr::CallClosure { closure, args, .. } => {
                    stack.push(closure);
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
                    for a in alts {
                        stack.push(&a.body);
                    }
                    if let Some(d) = default {
                        stack.push(d);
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
                | CoreExpr::Erased => {}
            }
        }
    }
}

pub(super) fn fill_closure_ops_for_targets(
    targets: &BitSet,
    can_perform: &[BitSet],
    out: &mut BitSet,
) {
    out.clear();
    for tid in targets.iter() {
        out.union_with(&can_perform[tid]);
    }
}

pub(super) fn analyze_program_effects(program: &CoreProgram) -> EffectProgramInfo {
    let mut fn_syms = SymTable::with_capacity(program.funcs.len());
    let mut func_ids = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        func_ids.push(fn_syms.intern(&f.name).as_usize());
    }
    let n = fn_syms.len();
    let fn_closure_targets = compute_fn_closure_targets(program, &fn_syms);

    let mut sets = EffectSetTable::new(n);
    intern_all_effect_ops(program, &mut sets.op_syms);
    let n_ops = sets.op_syms.len();
    let mut closure_ops = BitSet::with_bits(n_ops);
    let mut next_ops = BitSet::with_bits(n_ops);
    let mut scratch: Vec<BitSet> = Vec::new();

    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            fill_closure_ops_for_targets(
                &fn_closure_targets[fid],
                &sets.can_perform,
                &mut closure_ops,
            );
            next_ops.clear();
            uncaught_ops_in_expr(
                &f.body,
                &sets.op_syms,
                FuncOps::Indexed(&fn_syms, &sets.can_perform),
                &closure_ops,
                &mut next_ops,
                &mut scratch,
            );
            if sets.can_perform[fid] != next_ops {
                sets.can_perform[fid].copy_from(&next_ops);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut op_kind_masks = vec![0u8; n_ops];
    let mut op_arities: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_ops];
    let mut all_handled_ops = BitSet::with_bits(n_ops);
    let empty_caught = BitSet::with_bits(n_ops);
    let mut caught_scratch = Vec::new();

    for (fi, f) in program.funcs.iter().enumerate() {
        let fid = func_ids[fi];
        let fn_targets = &fn_closure_targets[fid];
        fill_closure_ops_for_targets(fn_targets, &sets.can_perform, &mut closure_ops);
        collect_handle_reachability(
            &f.body,
            &empty_caught,
            &fn_syms,
            &sets.op_syms,
            &sets.can_perform,
            fn_targets,
            &closure_ops,
            &mut sets.reachable,
            &mut op_kind_masks,
            &mut op_arities,
            &mut all_handled_ops,
            &mut caught_scratch,
        );
    }

    let mut caller_reach = BitSet::with_bits(n_ops);
    let mut reach_scratch = Vec::new();
    // Propagate handled op reachability across callees inside effectful functions.
    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            if sets.reachable[fid].is_empty() {
                continue;
            }
            caller_reach.copy_from(&sets.reachable[fid]);
            let fn_targets = &fn_closure_targets[fid];
            fill_closure_ops_for_targets(fn_targets, &sets.can_perform, &mut closure_ops);
            changed |= propagate_reachability_in_expr(
                &f.body,
                &caller_reach,
                &fn_syms,
                &sets.op_syms,
                &sets.can_perform,
                fn_targets,
                &closure_ops,
                &mut sets.reachable,
                &mut reach_scratch,
            );
        }
        if !changed {
            break;
        }
    }

    for &fid in &func_ids {
        if sets.can_perform[fid].is_empty() || sets.reachable[fid].is_empty() {
            continue;
        }
        sets.eff_ops[fid].copy_from(&sets.can_perform[fid]);
        sets.eff_ops[fid].intersect_with(&sets.reachable[fid]);
    }

    let mut bounce_funcs = BitSet::with_bits(n);
    for (fid, ops) in sets.eff_ops.iter().enumerate() {
        if ops.is_empty() {
            continue;
        }
        let needs_bounce = ops.iter().any(|op_id| {
            let has_non_tr = (op_kind_masks[op_id] & OP_KIND_NON_TR_BIT) != 0;
            has_non_tr || op_arities[op_id].len() > 1
        });
        if needs_bounce {
            bounce_funcs.insert(fid);
        }
    }

    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            let has_bounce_closures = fn_closure_targets[fid]
                .iter()
                .any(|t| bounce_funcs.contains(t));
            if !sets.eff_ops[fid].is_empty()
                && !bounce_funcs.contains(fid)
                && expr_calls_bounce_uncaught(
                    &f.body,
                    &empty_caught,
                    &fn_syms,
                    &sets.op_syms,
                    &bounce_funcs,
                    &sets.eff_ops,
                    has_bounce_closures,
                    &mut caught_scratch,
                )
            {
                bounce_funcs.insert(fid);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut fn_bounce_closures = BitSet::with_bits(n);
    for (fid, targets) in fn_closure_targets.iter().enumerate() {
        if targets.iter().any(|t| bounce_funcs.contains(t)) {
            fn_bounce_closures.insert(fid);
        }
    }
    let mut tail_resumptive_funcs = BitSet::with_bits(n);
    for (fid, ops) in sets.eff_ops.iter().enumerate() {
        if !ops.is_empty() && !bounce_funcs.contains(fid) {
            tail_resumptive_funcs.insert(fid);
        }
    }

    // Sort handled op names lexicographically to preserve legacy evidence slot & op_id ordering.
    let mut sorted_handled: Vec<(String, usize)> = all_handled_ops
        .iter()
        .map(|op_id| (sets.op_syms.resolve(SymId(op_id as u32)).to_owned(), op_id))
        .collect();
    sorted_handled.sort_by(|a, b| a.0.cmp(&b.0));

    let mut evidence_slots = Vec::with_capacity(sorted_handled.len());
    let mut op_to_slot = BTreeMap::new();
    let mut op_ids = BTreeMap::new();
    for (slot_index, (op_name, op_id)) in sorted_handled.into_iter().enumerate() {
        let is_tail_resumptive =
            (op_kind_masks[op_id] & OP_KIND_NON_TR_BIT) == 0 && op_arities[op_id].len() <= 1;
        evidence_slots.push(EvidenceSlot {
            op_name: op_name.clone(),
            slot_index,
            is_tail_resumptive,
        });
        op_to_slot.insert(op_name.clone(), slot_index);
        op_ids.insert(op_name, slot_index as i64);
    }

    let tr_op_arities: BTreeMap<String, usize> = op_arities
        .into_iter()
        .enumerate()
        .filter_map(|(op_id, arities)| {
            if arities.len() == 1 {
                let name = sets.op_syms.resolve(SymId(op_id as u32)).to_owned();
                arities.into_iter().next().map(|arity| (name, arity))
            } else {
                None
            }
        })
        .collect();

    let eff_ops: Vec<BTreeSet<String>> = sets
        .eff_ops
        .iter()
        .map(|bs| sets.bitset_to_names(bs))
        .collect();

    EffectProgramInfo {
        fn_syms,
        eff_ops,
        tr_op_arities,
        tail_resumptive_funcs,
        bounce_funcs,
        op_ids,
        fn_bounce_closures,
        evidence_slots,
        op_to_slot,
    }
}

pub(super) const OP_KIND_NON_TR_BIT: u8 = 1 << 0;

#[derive(Clone, Copy)]
pub(super) enum FuncOps<'a> {
    Map(&'a BTreeMap<String, BitSet>),
    Indexed(&'a SymTable, &'a [BitSet]),
}

impl<'a> FuncOps<'a> {
    #[inline]
    fn get(self, name: &str) -> Option<&'a BitSet> {
        match self {
            Self::Map(m) => m.get(name),
            Self::Indexed(syms, ops) => syms.get(name).map(|id| &ops[id.as_usize()]),
        }
    }
}

pub(super) fn uncaught_ops_in_expr_names(
    expr: &CoreExpr,
    func_ops: &BTreeMap<String, BTreeSet<String>>,
    closure_ops: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut op_syms = SymTable::new();
    let mut fn_ops_bs = BTreeMap::new();
    for (fname, ops) in func_ops {
        let mut bs = BitSet::new();
        for op in ops {
            bs.insert(op_syms.intern(op).as_usize());
        }
        fn_ops_bs.insert(fname.clone(), bs);
    }
    let mut clos_bs = BitSet::new();
    for op in closure_ops {
        clos_bs.insert(op_syms.intern(op).as_usize());
    }
    let mut out = BitSet::new();
    let mut scratch = Vec::new();
    uncaught_ops_in_expr(
        expr,
        &op_syms,
        FuncOps::Map(&fn_ops_bs),
        &clos_bs,
        &mut out,
        &mut scratch,
    );
    out.iter()
        .filter(|&id| id < op_syms.len())
        .map(|id| op_syms.resolve(SymId(id as u32)).to_owned())
        .collect()
}

pub(super) fn uncaught_ops_in_expr(
    expr: &CoreExpr,
    op_syms: &SymTable,
    func_ops: FuncOps<'_>,
    closure_ops: &BitSet,
    out: &mut BitSet,
    scratch: &mut Vec<BitSet>,
) {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            if let Some(id) = op_syms.get(op) {
                out.insert(id.as_usize());
            }
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::App { func, args, .. } => {
            if let Some(ops) = func_ops.get(func) {
                out.union_with(ops);
            }
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::Closure { captures, .. } => {
            for c in captures {
                uncaught_ops_in_expr(c, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            uncaught_ops_in_expr(closure, op_syms, func_ops, closure_ops, out, scratch);
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
            out.union_with(closure_ops);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if is_valid_single_shot_handle(handlers) {
                let mut body_ops = scratch.pop().unwrap_or_default();
                body_ops.clear();
                uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, &mut body_ops, scratch);
                for h in handlers {
                    if let Some(id) = op_syms.get(&h.op) {
                        body_ops.remove(id.as_usize());
                    }
                    uncaught_ops_in_expr(&h.body, op_syms, func_ops, closure_ops, out, scratch);
                }
                out.union_with(&body_ops);
                scratch.push(body_ops);
                if let Some((_, r)) = ret {
                    uncaught_ops_in_expr(r, op_syms, func_ops, closure_ops, out, scratch);
                }
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            uncaught_ops_in_expr(value, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                uncaught_ops_in_expr(&b.value, op_syms, func_ops, closure_ops, out, scratch);
            }
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            uncaught_ops_in_expr(e, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Throw(e) => {
            uncaught_ops_in_expr(e, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::While { cond, body } => {
            uncaught_ops_in_expr(cond, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(handler, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            uncaught_ops_in_expr(cond, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(then_br, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(else_br, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            uncaught_ops_in_expr(scrutinee, op_syms, func_ops, closure_ops, out, scratch);
            for a in alts {
                uncaught_ops_in_expr(&a.body, op_syms, func_ops, closure_ops, out, scratch);
            }
            if let Some(d) = default {
                uncaught_ops_in_expr(d, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_handle_reachability(
    expr: &CoreExpr,
    caught: &BitSet,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    can_perform: &[BitSet],
    closure_targets: &BitSet,
    closure_ops: &BitSet,
    reachable: &mut [BitSet],
    op_kind_masks: &mut [u8],
    op_arities: &mut [BTreeSet<usize>],
    all_handled_ops: &mut BitSet,
    caught_scratch: &mut Vec<BitSet>,
) {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(handlers) {
                return;
            }
            let mut inner_caught = caught_scratch.pop().unwrap_or_default();
            inner_caught.copy_from(caught);
            for h in handlers {
                if let Some(op_id) = op_syms.get(&h.op).map(|id| id.as_usize()) {
                    all_handled_ops.insert(op_id);
                    inner_caught.insert(op_id);
                    let eff_kind = if is_single_shot_tr_handler(h) {
                        op_arities[op_id].insert(h.params.len());
                        HandlerKind::TailResumptive
                    } else {
                        h.kind
                    };
                    if eff_kind != HandlerKind::TailResumptive {
                        op_kind_masks[op_id] |= OP_KIND_NON_TR_BIT;
                    }
                }
                collect_handle_reachability(
                    &h.body,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
            collect_handle_reachability(
                body,
                &inner_caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            caught_scratch.push(inner_caught);
            if let Some((_, r)) = ret {
                collect_handle_reachability(
                    r,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::App { func, args, .. }
        | CoreExpr::Closure {
            func,
            captures: args,
        } => {
            if let Some(fid) = fn_syms.get(func) {
                let fidx = fid.as_usize();
                for op_id in can_perform[fidx].iter() {
                    if caught.contains(op_id) {
                        reachable[fidx].insert(op_id);
                    }
                }
            }
            for a in args {
                collect_handle_reachability(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            for target in closure_targets.iter() {
                for op_id in can_perform[target].iter() {
                    if caught.contains(op_id) && closure_ops.contains(op_id) {
                        reachable[target].insert(op_id);
                    }
                }
            }
            collect_handle_reachability(
                closure,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            for a in args {
                collect_handle_reachability(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_handle_reachability(
                value,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_handle_reachability(
                    &b.value,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            collect_handle_reachability(
                e,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::Throw(e) => {
            collect_handle_reachability(
                e,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::While { cond, body } => {
            collect_handle_reachability(
                cond,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            collect_handle_reachability(
                handler,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_handle_reachability(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            for sub in [cond, then_br, else_br] {
                collect_handle_reachability(
                    sub,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_handle_reachability(
                scrutinee,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            for a in alts {
                collect_handle_reachability(
                    &a.body,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
            if let Some(d) = default {
                collect_handle_reachability(
                    d,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn propagate_reachability_in_expr(
    expr: &CoreExpr,
    caller_reach: &BitSet,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    can_perform: &[BitSet],
    closure_targets: &BitSet,
    closure_ops: &BitSet,
    reachable: &mut [BitSet],
    reach_scratch: &mut Vec<BitSet>,
) -> bool {
    let mut changed = false;
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(handlers) {
                return false;
            }
            let mut inner_reach = reach_scratch.pop().unwrap_or_default();
            inner_reach.copy_from(caller_reach);
            for h in handlers {
                if let Some(op_id) = op_syms.get(&h.op) {
                    inner_reach.remove(op_id.as_usize());
                }
                changed |= propagate_reachability_in_expr(
                    &h.body,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
            changed |= propagate_reachability_in_expr(
                body,
                &inner_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            reach_scratch.push(inner_reach);
            if let Some((_, r)) = ret {
                changed |= propagate_reachability_in_expr(
                    r,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::App { func, args, .. }
        | CoreExpr::Closure {
            func,
            captures: args,
        } => {
            if let Some(fid) = fn_syms.get(func) {
                let fidx = fid.as_usize();
                for op_id in can_perform[fidx].iter() {
                    if caller_reach.contains(op_id) {
                        changed |= reachable[fidx].insert(op_id);
                    }
                }
            }
            for a in args {
                changed |= propagate_reachability_in_expr(
                    a,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            for target in closure_targets.iter() {
                for op_id in can_perform[target].iter() {
                    if caller_reach.contains(op_id) && closure_ops.contains(op_id) {
                        changed |= reachable[target].insert(op_id);
                    }
                }
            }
            changed |= propagate_reachability_in_expr(
                closure,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            for a in args {
                changed |= propagate_reachability_in_expr(
                    a,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            changed |= propagate_reachability_in_expr(
                value,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                changed |= propagate_reachability_in_expr(
                    &b.value,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            changed |= propagate_reachability_in_expr(
                e,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::Throw(e) => {
            changed |= propagate_reachability_in_expr(
                e,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::While { cond, body } => {
            changed |= propagate_reachability_in_expr(
                cond,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            changed |= propagate_reachability_in_expr(
                handler,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                changed |= propagate_reachability_in_expr(
                    a,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            for sub in [cond, then_br, else_br] {
                changed |= propagate_reachability_in_expr(
                    sub,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            changed |= propagate_reachability_in_expr(
                scrutinee,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            for a in alts {
                changed |= propagate_reachability_in_expr(
                    &a.body,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
            if let Some(d) = default {
                changed |= propagate_reachability_in_expr(
                    d,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        _ => {}
    }
    changed
}

#[allow(clippy::too_many_arguments)]
pub(super) fn expr_calls_bounce_uncaught(
    expr: &CoreExpr,
    caught: &BitSet,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    bounce_funcs: &BitSet,
    eff_ops: &[BitSet],
    has_bounce_closures: bool,
    caught_scratch: &mut Vec<BitSet>,
) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            (fn_syms.get(func).is_some_and(|id| {
                let fid = id.as_usize();
                bounce_funcs.contains(fid)
                    && !eff_ops[fid].is_empty()
                    && !eff_ops[fid].is_subset(caught)
            })) || args.iter().any(|a| {
                expr_calls_bounce_uncaught(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            })
        }
        CoreExpr::Closure { func, captures } => {
            (fn_syms.get(func).is_some_and(|id| {
                let fid = id.as_usize();
                bounce_funcs.contains(fid)
                    && !eff_ops[fid].is_empty()
                    && !eff_ops[fid].is_subset(caught)
            })) || captures.iter().any(|c| {
                expr_calls_bounce_uncaught(
                    c,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            })
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_calls_bounce_uncaught(
                    closure,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
                || args.iter().any(|a| {
                    expr_calls_bounce_uncaught(
                        a,
                        caught,
                        fn_syms,
                        op_syms,
                        bounce_funcs,
                        eff_ops,
                        has_bounce_closures,
                        caught_scratch,
                    )
                })
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught_scratch.pop().unwrap_or_default();
            inner.copy_from(caught);
            for h in handlers {
                if let Some(op_id) = op_syms.get(&h.op) {
                    inner.insert(op_id.as_usize());
                }
                if expr_calls_bounce_uncaught(
                    &h.body,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                ) {
                    caught_scratch.push(inner);
                    return true;
                }
            }
            if let Some((_, r)) = ret
                && expr_calls_bounce_uncaught(
                    r,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            {
                caught_scratch.push(inner);
                return true;
            }
            let res = expr_calls_bounce_uncaught(
                body,
                &inner,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            );
            caught_scratch.push(inner);
            res
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_calls_bounce_uncaught(
                value,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                expr_calls_bounce_uncaught(
                    &b.value,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            }) || expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_calls_bounce_uncaught(
                e,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Throw(e) => expr_calls_bounce_uncaught(
            e,
            caught,
            fn_syms,
            op_syms,
            bounce_funcs,
            eff_ops,
            has_bounce_closures,
            caught_scratch,
        ),
        CoreExpr::While { cond, body } => {
            expr_calls_bounce_uncaught(
                cond,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                handler,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(|a| {
            expr_calls_bounce_uncaught(
                a,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_calls_bounce_uncaught(
                cond,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                then_br,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                else_br,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_calls_bounce_uncaught(
                scrutinee,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || alts.iter().any(|a| {
                expr_calls_bounce_uncaught(
                    &a.body,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            }) || default.as_deref().is_some_and(|d| {
                expr_calls_bounce_uncaught(
                    d,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            })
        }
        _ => false,
    }
}

#[derive(Clone)]
pub(super) struct EvidenceEnv {
    ev_vec: Option<String>,
    active_ops: BTreeMap<String, usize>,
}

pub(super) fn ensure_evidence_vec_ctor(ctors: &mut BTreeMap<String, CtorInfo>, slot_count: usize) {
    if slot_count == 0 {
        return;
    }
    let field_names: Vec<String> = (0..slot_count).map(|i| format!("slot_{i}")).collect();
    let field_name_refs: Vec<&str> = field_names.iter().map(String::as_str).collect();
    let field_types = vec![ValType::Unknown; slot_count];
    crate::builtins::insert_ctor(
        ctors,
        None,
        "__EvidenceVec",
        TAG_EVIDENCE_VEC,
        &field_name_refs,
        &field_types,
    );
}

pub(super) fn lower_tail_resumptive_cross_fn(
    program: &mut CoreProgram,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    stats: &mut OptimizationStats,
) {
    ensure_evidence_vec_ctor(&mut program.ctors, info.evidence_slots.len());

    for func in &mut program.funcs {
        if info.ops(&func.name).is_none() || !info.is_tr(&func.name) {
            continue;
        }
        let mut new_params = vec!["__ev_vec".to_owned()];
        let mut new_types = vec![ValType::HeapPtr];
        new_params.append(&mut func.params);
        new_types.append(&mut func.param_types);
        func.params = new_params;
        func.param_types = new_types;
        if !func.erased_params.is_empty() {
            func.erased_params = func.erased_params.iter().map(|i| i + 1).collect();
        }
        if !func.unique_params.is_empty() {
            func.unique_params = func.unique_params.iter().map(|i| i + 1).collect();
        }
    }

    for func in &mut program.funcs {
        let mut active_ops = BTreeMap::new();
        let ev_vec = if info.is_tr(&func.name)
            && let Some(ops) = info.ops(&func.name)
        {
            for op in ops {
                let param_len = info.tr_op_arities.get(op).copied().unwrap_or(0);
                active_ops.insert(op.clone(), param_len);
            }
            Some("__ev_vec".to_owned())
        } else {
            None
        };
        let ev_env = EvidenceEnv { ev_vec, active_ops };
        func.body = rewrite_tr_evidence(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &ev_env,
            info,
            fresh,
            lifted,
            top_fns,
            stats,
        );
    }
}

pub(super) fn build_evidence_vector_binding(
    outer_vec: Option<&str>,
    ev_vec_var: String,
    overrides: &BTreeMap<usize, CoreExpr>,
    slot_count: usize,
    body: CoreExpr,
    fresh: &mut usize,
) -> CoreExpr {
    if let Some(outer_name) = outer_vec {
        let outer_bindings: Vec<String> = (0..slot_count)
            .map(|_| {
                let id = *fresh;
                *fresh += 1;
                format!("__ev_outer_{id}")
            })
            .collect();
        let fields: Vec<CoreExpr> = (0..slot_count)
            .map(|idx| {
                overrides
                    .get(&idx)
                    .cloned()
                    .unwrap_or_else(|| CoreExpr::Var(outer_bindings[idx].clone()))
            })
            .collect();
        let let_vec = CoreExpr::Let {
            name: ev_vec_var,
            value: Box::new(CoreExpr::MakeCon {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: "__EvidenceVec".to_owned(),
                fields,
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        };
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(outer_name.to_owned())),
            alts: vec![CoreAlt {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: "__EvidenceVec".to_owned(),
                bindings: outer_bindings,
                body: let_vec,
            }],
            default: None,
        }
    } else {
        let fields: Vec<CoreExpr> = (0..slot_count)
            .map(|idx| overrides.get(&idx).cloned().unwrap_or(CoreExpr::IntLit(0)))
            .collect();
        CoreExpr::Let {
            name: ev_vec_var,
            value: Box::new(CoreExpr::MakeCon {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: "__EvidenceVec".to_owned(),
                fields,
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        }
    }
}

pub(super) fn rewrite_tr_evidence(
    expr: CoreExpr,
    ev_env: &EvidenceEnv,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(&handlers) {
                return CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                };
            }
            let rewritten_handlers: Vec<CoreHandler> = handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    params: h.params,
                    kind: h.kind,
                    body: rewrite_tr_evidence(h.body, ev_env, info, fresh, lifted, top_fns, stats),
                })
                .collect();
            let rewritten_ret = ret.map(|(v, b)| {
                (
                    v,
                    Box::new(rewrite_tr_evidence(
                        *b, ev_env, info, fresh, lifted, top_fns, stats,
                    )),
                )
            });

            let calls_tr =
                expr_calls_any_in_bitset(&body, &info.fn_syms, &info.tail_resumptive_funcs);
            if !calls_tr {
                let mut shadowed_env = ev_env.clone();
                for h in &rewritten_handlers {
                    shadowed_env.active_ops.remove(&h.op);
                }
                let rewritten_body =
                    rewrite_tr_evidence(*body, &shadowed_env, info, fresh, lifted, top_fns, stats);
                return CoreExpr::Handle {
                    body: Box::new(rewritten_body),
                    handlers: rewritten_handlers,
                    ret: rewritten_ret,
                };
            }

            let mut overrides = BTreeMap::new();
            let mut inner_env = ev_env.clone();
            let ev_vec_id = *fresh;
            *fresh += 1;
            let ev_vec_var = format!("__ev_vec_{ev_vec_id}");
            inner_env.ev_vec = Some(ev_vec_var.clone());

            for h in &rewritten_handlers {
                if is_single_shot_tr_handler(h) {
                    let ev_clo = lift_tr_evidence_closure(h, fresh, lifted, top_fns);
                    if let Some(&slot_idx) = info.op_to_slot.get(&h.op) {
                        overrides.insert(slot_idx, ev_clo);
                    }
                    inner_env.active_ops.insert(h.op.clone(), h.params.len());
                } else {
                    inner_env.active_ops.remove(&h.op);
                }
            }
            let rewritten_body =
                rewrite_tr_evidence(*body, &inner_env, info, fresh, lifted, top_fns, stats);
            let mut wrapped_body = build_evidence_vector_binding(
                ev_env.ev_vec.as_deref(),
                ev_vec_var,
                &overrides,
                info.evidence_slots.len(),
                rewritten_body,
                fresh,
            );

            let all_tr = rewritten_handlers.iter().all(is_single_shot_tr_handler);
            let calls_bounce =
                expr_calls_any_in_bitset(&wrapped_body, &info.fn_syms, &info.bounce_funcs);
            if all_tr && !calls_bounce {
                stats.tail_resumptive_handlers += 1;
                wrapped_body = inline_tail_resumptive(wrapped_body, &rewritten_handlers, fresh);
                return wrap_ret(wrapped_body, rewritten_ret);
            }
            CoreExpr::Handle {
                body: Box::new(wrapped_body),
                handlers: rewritten_handlers,
                ret: rewritten_ret,
            }
        }
        CoreExpr::Perform { eff, op, args } => {
            let new_args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| rewrite_tr_evidence(a, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            if let Some(&param_len) = ev_env.active_ops.get(&op)
                && let Some(ev_vec_var) = &ev_env.ev_vec
                && let Some(&slot_idx) = info.op_to_slot.get(&op)
            {
                lower_tr_evidence_perform_slot(
                    eff, op, new_args, ev_vec_var, slot_idx, param_len, fresh,
                )
            } else {
                CoreExpr::Perform {
                    eff,
                    op,
                    args: new_args,
                }
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } if info.is_tr(&func) => {
            let new_args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| rewrite_tr_evidence(a, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            let needed = info.ops(&func).expect("tr func has ops");
            if let Some(missing) = needed
                .iter()
                .find(|op| !ev_env.active_ops.contains_key(*op))
            {
                return CoreExpr::Perform {
                    eff: None,
                    op: missing.clone(),
                    args: Vec::new(),
                };
            }
            let ev_vec_var = ev_env
                .ev_vec
                .as_ref()
                .expect("active_ops non-empty implies ev_vec");
            let mut full_args = Vec::with_capacity(1 + new_args.len());
            full_args.push(CoreExpr::Var(ev_vec_var.clone()));
            full_args.extend(new_args);
            CoreExpr::App {
                func,
                args: full_args,
                is_tail,
            }
        }
        CoreExpr::Closure { func, captures } if info.is_tr(&func) => {
            let new_caps: Vec<CoreExpr> = captures
                .into_iter()
                .map(|c| rewrite_tr_evidence(c, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            let needed = info.ops(&func).expect("tr func has ops");
            if let Some(missing) = needed
                .iter()
                .find(|op| !ev_env.active_ops.contains_key(*op))
            {
                return CoreExpr::Perform {
                    eff: None,
                    op: missing.clone(),
                    args: Vec::new(),
                };
            }
            let ev_vec_var = ev_env
                .ev_vec
                .as_ref()
                .expect("active_ops non-empty implies ev_vec");
            let mut full_caps = Vec::with_capacity(1 + new_caps.len());
            full_caps.push(CoreExpr::Var(ev_vec_var.clone()));
            full_caps.extend(new_caps);
            CoreExpr::Closure {
                func,
                captures: full_caps,
            }
        }
        other => map_expr_children(other, &mut |child| {
            rewrite_tr_evidence(child, ev_env, info, fresh, lifted, top_fns, stats)
        }),
    }
}

pub(super) fn lower_tr_evidence_perform_slot(
    eff: Option<String>,
    op: String,
    args: Vec<CoreExpr>,
    ev_vec_var: &str,
    slot_idx: usize,
    param_len: usize,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len {
        return CoreExpr::Perform { eff, op, args };
    }
    let mut bindings = Vec::with_capacity(slot_idx + 1);
    for _ in 0..slot_idx {
        let id = *fresh;
        *fresh += 1;
        bindings.push(format!("__ev_unused_{id}"));
    }
    let clo_id = *fresh;
    *fresh += 1;
    let clo_var = format!("__ev_clo_{clo_id}");
    bindings.push(clo_var.clone());

    let call = lower_tr_evidence_perform(eff, op, args, CoreExpr::Var(clo_var), param_len, fresh);
    CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(ev_vec_var.to_owned())),
        alts: vec![CoreAlt {
            tag: TAG_EVIDENCE_VEC,
            ctor_name: "__EvidenceVec".to_owned(),
            bindings,
            body: call,
        }],
        default: None,
    }
}

pub(super) fn lower_tr_evidence_perform(
    eff: Option<String>,
    op: String,
    args: Vec<CoreExpr>,
    ev_clo: CoreExpr,
    param_len: usize,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len {
        return CoreExpr::Perform { eff, op, args };
    }
    if param_len == 0 {
        if args.is_empty() {
            return CoreExpr::CallClosure {
                closure: Box::new(ev_clo),
                args: vec![CoreExpr::UnitLit],
                is_tail: false,
            };
        }
        if args.len() == 1 {
            return CoreExpr::CallClosure {
                closure: Box::new(ev_clo),
                args,
                is_tail: false,
            };
        }
        let mut out = CoreExpr::CallClosure {
            closure: Box::new(ev_clo),
            args: vec![CoreExpr::UnitLit],
            is_tail: false,
        };
        for a in args.into_iter().rev() {
            let id = *fresh;
            *fresh += 1;
            out = CoreExpr::Let {
                name: format!("__tr_unused_{id}"),
                value: Box::new(a),
                body: Box::new(out),
                purity: Purity::TotalPure,
            };
        }
        return out;
    }
    if args.len() == param_len {
        return CoreExpr::CallClosure {
            closure: Box::new(ev_clo),
            args,
            is_tail: false,
        };
    }
    let mut bindings = Vec::with_capacity(args.len());
    let mut head_vars = Vec::with_capacity(param_len);
    for (idx, a) in args.into_iter().enumerate() {
        let id = *fresh;
        *fresh += 1;
        if idx < param_len {
            let v = format!("__tr_arg_{id}");
            head_vars.push(CoreExpr::Var(v.clone()));
            bindings.push((v, a));
        } else {
            bindings.push((format!("__tr_unused_{id}"), a));
        }
    }
    let mut out = CoreExpr::CallClosure {
        closure: Box::new(ev_clo),
        args: head_vars,
        is_tail: false,
    };
    for (name, val) in bindings.into_iter().rev() {
        out = CoreExpr::Let {
            name,
            value: Box::new(val),
            body: Box::new(out),
            purity: Purity::TotalPure,
        };
    }
    out
}

pub(super) fn lift_tr_evidence_closure(
    h: &CoreHandler,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let CoreExpr::Resume(val) = &h.body else {
        unreachable!("lift_tr_evidence_closure called on non-TailResumptive handler");
    };
    let mut fv = BTreeSet::new();
    collect_free_vars(val, &mut fv);
    for p in &h.params {
        fv.remove(p);
    }
    for tf in top_fns.iter() {
        fv.remove(tf);
    }
    let captures: Vec<String> = fv.into_iter().collect();

    let id = *fresh;
    *fresh += 1;
    let fn_name = format!("__ev_h_{id}");
    let mut params = captures.clone();
    if h.params.is_empty() {
        params.push(format!("__ev_unit_{id}"));
    } else {
        params.extend(h.params.iter().cloned());
    }
    let param_types = vec![ValType::Unknown; params.len()];
    let body = (**val).clone();
    top_fns.insert(fn_name.clone());
    lifted.push(CoreFunc {
        name: fn_name.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&body),
        body,
    });
    CoreExpr::Closure {
        func: fn_name,
        captures: captures.into_iter().map(CoreExpr::Var).collect(),
    }
}

pub(super) fn expr_calls_any_in_bitset(
    root: &CoreExpr,
    fn_syms: &SymTable,
    targets: &BitSet,
) -> bool {
    if targets.is_empty() {
        return false;
    }
    let mut stack: Vec<&CoreExpr> = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(func)
                    && targets.contains(id.as_usize())
                {
                    return true;
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = fn_syms.get(func)
                    && targets.contains(id.as_usize())
                {
                    return true;
                }
                stack.extend(captures);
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
            | CoreExpr::Throw(e) => stack.push(e),
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::Jump { args, .. } => stack.extend(args),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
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
                for a in alts {
                    stack.push(&a.body);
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
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            _ => {}
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_bounce_handle_for_outer(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    in_bounce_fn: bool,
    fn_has_bounce_closures: bool,
    handled_ops: &BTreeSet<String>,
    outer_ops: &BTreeSet<String>,
    func_ops: &mut BTreeMap<String, BTreeSet<String>>,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    bounce_returning_funcs: &mut BTreeSet<String>,
    handle_dispatch_funcs: &mut BTreeSet<String>,
) -> CoreExpr {
    let empty_closures = BTreeSet::new();
    let closure_ops = if fn_has_bounce_closures {
        outer_ops
    } else {
        &empty_closures
    };
    let mut remaining = uncaught_ops_in_expr_names(&body, func_ops, closure_ops);
    for op in handled_ops {
        remaining.remove(op);
    }
    for h in handlers {
        remaining.extend(uncaught_ops_in_expr_names(&h.body, func_ops, closure_ops));
    }
    if let Some((_, r)) = &ret {
        remaining.extend(uncaught_ops_in_expr_names(r, func_ops, closure_ops));
    }
    let emit_bounce = in_bounce_fn || !remaining.is_disjoint(outer_ops);
    let lowered = lower_handle_on_bounce(
        body,
        handlers,
        ret,
        emit_bounce,
        fn_has_bounce_closures,
        info,
        fresh,
        lifted,
        top_fns,
        bounce_returning_funcs,
        handle_dispatch_funcs,
    );
    if emit_bounce && let CoreExpr::App { ref func, .. } = lowered {
        func_ops.insert(func.clone(), remaining);
    }
    lowered
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_handles_in_expr(
    expr: CoreExpr,
    info: &EffectProgramInfo,
    in_bounce_fn: bool,
    fn_has_bounce_closures: bool,
    outer_ops: &BTreeSet<String>,
    func_ops: &mut BTreeMap<String, BTreeSet<String>>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    bounce_returning_funcs: &mut BTreeSet<String>,
    handle_dispatch_funcs: &mut BTreeSet<String>,
    used_bounce: &mut bool,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(&handlers) {
                return CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                };
            }
            let mut next_outer = outer_ops.clone();
            for h in &handlers {
                next_outer.insert(h.op.clone());
            }
            let body = Box::new(lower_handles_in_expr(
                *body,
                info,
                in_bounce_fn,
                fn_has_bounce_closures,
                &next_outer,
                func_ops,
                fresh,
                lifted,
                top_fns,
                bounce_returning_funcs,
                handle_dispatch_funcs,
                used_bounce,
                stats,
            ));
            let handlers: Vec<CoreHandler> = handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    params: h.params,
                    kind: h.kind,
                    body: lower_handles_in_expr(
                        h.body,
                        info,
                        in_bounce_fn,
                        fn_has_bounce_closures,
                        outer_ops,
                        func_ops,
                        fresh,
                        lifted,
                        top_fns,
                        bounce_returning_funcs,
                        handle_dispatch_funcs,
                        used_bounce,
                        stats,
                    ),
                })
                .collect();
            let ret = ret.map(|(v, r)| {
                (
                    v,
                    Box::new(lower_handles_in_expr(
                        *r,
                        info,
                        in_bounce_fn,
                        fn_has_bounce_closures,
                        outer_ops,
                        func_ops,
                        fresh,
                        lifted,
                        top_fns,
                        bounce_returning_funcs,
                        handle_dispatch_funcs,
                        used_bounce,
                        stats,
                    )),
                )
            });

            let handled_ops: BTreeSet<String> = handlers.iter().map(|h| h.op.clone()).collect();
            let needs_bounce =
                expr_calls_bounce_any(&body, bounce_returning_funcs, fn_has_bounce_closures)
                    || (in_bounce_fn && contains_uncaught_perform(&body, &handled_ops));
            if needs_bounce {
                *used_bounce = true;
                stats.general_cont_handlers += 1;
                return emit_bounce_handle_for_outer(
                    *body,
                    &handlers,
                    ret,
                    in_bounce_fn,
                    fn_has_bounce_closures,
                    &handled_ops,
                    outer_ops,
                    func_ops,
                    info,
                    fresh,
                    lifted,
                    top_fns,
                    bounce_returning_funcs,
                    handle_dispatch_funcs,
                );
            }
            if handlers.iter().all(is_single_shot_tr_handler) {
                stats.tail_resumptive_handlers += 1;
                let res = inline_tail_resumptive(*body, &handlers, fresh);
                wrap_ret(res, ret)
            } else {
                stats.general_cont_handlers += 1;
                let tr_only: Vec<CoreHandler> = handlers
                    .iter()
                    .filter(|h| is_single_shot_tr_handler(h))
                    .cloned()
                    .collect();
                let pre_inlined = if tr_only.is_empty() {
                    *body
                } else {
                    inline_tail_resumptive(*body, &tr_only, fresh)
                };
                if has_nonlinear_handled_perform(&pre_inlined, &handled_ops) {
                    *used_bounce = true;
                    return emit_bounce_handle_for_outer(
                        pre_inlined,
                        &handlers,
                        ret,
                        in_bounce_fn,
                        fn_has_bounce_closures,
                        &handled_ops,
                        outer_ops,
                        func_ops,
                        info,
                        fresh,
                        lifted,
                        top_fns,
                        bounce_returning_funcs,
                        handle_dispatch_funcs,
                    );
                }
                lower_general_handle(pre_inlined, &handlers, ret, fresh, lifted, top_fns)
            }
        }
        other => map_expr_children(other, &mut |child| {
            lower_handles_in_expr(
                child,
                info,
                in_bounce_fn,
                fn_has_bounce_closures,
                outer_ops,
                func_ops,
                fresh,
                lifted,
                top_fns,
                bounce_returning_funcs,
                handle_dispatch_funcs,
                used_bounce,
                stats,
            )
        }),
    }
}

pub(super) fn contains_handled_perform(expr: &CoreExpr, handled_ops: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            handled_ops.contains(op)
                || args
                    .iter()
                    .any(|a| contains_handled_perform(a, handled_ops))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            contains_handled_perform(value, handled_ops)
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_handled_perform(&b.value, handled_ops))
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => contains_handled_perform(e, handled_ops),
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| contains_handled_perform(a, handled_ops)),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_handled_perform(closure, handled_ops)
                || args
                    .iter()
                    .any(|a| contains_handled_perform(a, handled_ops))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_handled_perform(cond, handled_ops)
                || contains_handled_perform(then_br, handled_ops)
                || contains_handled_perform(else_br, handled_ops)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_handled_perform(scrutinee, handled_ops)
                || alts
                    .iter()
                    .any(|a| contains_handled_perform(&a.body, handled_ops))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_handled_perform(d, handled_ops))
        }
        CoreExpr::While { cond, body } => {
            contains_handled_perform(cond, handled_ops)
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_handled_perform(body, handled_ops)
                || contains_handled_perform(handler, handled_ops)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut rem = handled_ops.clone();
            for h in handlers {
                rem.remove(&h.op);
            }
            (!rem.is_empty() && contains_handled_perform(body, &rem))
                || handlers
                    .iter()
                    .any(|h| contains_handled_perform(&h.body, handled_ops))
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_handled_perform(r, handled_ops))
        }
        _ => false,
    }
}

pub(super) fn has_nonlinear_handled_perform(
    expr: &CoreExpr,
    handled_ops: &BTreeSet<String>,
) -> bool {
    match expr {
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_handled_perform(body, handled_ops)
                || contains_handled_perform(handler, handled_ops)
        }
        CoreExpr::While { cond, body } => {
            contains_handled_perform(cond, handled_ops)
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::Throw(e) => contains_handled_perform(e, handled_ops),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_handled_perform(&b.value, handled_ops))
                || has_nonlinear_handled_perform(body, handled_ops)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_handled_perform(body, handled_ops)
                || contains_handled_perform(cont, handled_ops)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_nonlinear_handled_perform(cond, handled_ops)
                || contains_handled_perform(then_br, handled_ops)
                || contains_handled_perform(else_br, handled_ops)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_nonlinear_handled_perform(scrutinee, handled_ops)
                || alts
                    .iter()
                    .any(|a| contains_handled_perform(&a.body, handled_ops))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_handled_perform(d, handled_ops))
        }
        CoreExpr::Let { value, body, .. } => {
            has_nonlinear_handled_perform(value, handled_ops)
                || has_nonlinear_handled_perform(body, handled_ops)
                || (!is_trivial_pure_for_let(value) && contains_handled_perform(body, handled_ops))
        }
        CoreExpr::LetThunk { value, body, .. } => {
            contains_handled_perform(value, handled_ops)
                || has_nonlinear_handled_perform(body, handled_ops)
        }
        CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| has_nonlinear_handled_perform(a, handled_ops)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_nonlinear_handled_perform(closure, handled_ops)
                || args
                    .iter()
                    .any(|a| has_nonlinear_handled_perform(a, handled_ops))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            has_nonlinear_handled_perform(e, handled_ops)
        }
        _ => false,
    }
}

pub(super) fn wrap_ret(expr: CoreExpr, ret: Option<(String, Box<CoreExpr>)>) -> CoreExpr {
    match ret {
        Some((rvar, rbody)) => CoreExpr::Let {
            name: rvar,
            value: Box::new(expr),
            body: rbody,
            purity: Purity::TotalPure,
        },
        None => expr,
    }
}

pub(super) fn inline_tail_resumptive(
    expr: CoreExpr,
    handlers: &[CoreHandler],
    fresh: &mut usize,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Perform { eff, op, args } => {
            if let Some(h) = handlers.iter().find(|h| h.op == op)
                && let CoreExpr::Resume(val) = &h.body
                && h.params.len() <= args.len()
            {
                let mut out = (**val).clone();
                let mut avoid = BTreeSet::new();
                for a in &args {
                    collect_free_vars(a, &mut avoid);
                }
                let mut renamed_params = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    if avoid.contains(p) {
                        let id = *fresh;
                        *fresh += 1;
                        let np = format!("{p}__tr_{id}");
                        out = rename_var_in_expr(out, p, &np);
                        renamed_params.push(np);
                    } else {
                        renamed_params.push(p.clone());
                    }
                }
                let mut bindings = Vec::with_capacity(args.len());
                for (idx, a) in args.into_iter().enumerate() {
                    if let Some(p) = renamed_params.get(idx) {
                        bindings.push((p.clone(), a));
                    } else {
                        let id = *fresh;
                        *fresh += 1;
                        bindings.push((format!("__tr_unused_{id}"), a));
                    }
                }
                for (name, val_expr) in bindings.into_iter().rev() {
                    out = CoreExpr::Let {
                        name,
                        value: Box::new(val_expr),
                        body: Box::new(out),
                        purity: Purity::TotalPure,
                    };
                }
                return out;
            }
            CoreExpr::Perform { eff, op, args }
        }
        other => other,
    })
}

pub(super) fn contains_any_perform(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args.iter().any(has_control_ops),
        CoreExpr::Perform { .. } => true,
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => contains_any_perform(value) || contains_any_perform(body),
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| contains_any_perform(&b.value)) || contains_any_perform(body)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_any_perform(e)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(contains_any_perform),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_any_perform(closure) || args.iter().any(contains_any_perform)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_any_perform(cond)
                || contains_any_perform(then_br)
                || contains_any_perform(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_any_perform(scrutinee)
                || alts.iter().any(|a| contains_any_perform(&a.body))
                || default.as_deref().is_some_and(contains_any_perform)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            contains_any_perform(body)
                || handlers.iter().any(|h| contains_any_perform(&h.body))
                || ret.as_ref().is_some_and(|(_, r)| contains_any_perform(r))
        }
        CoreExpr::Throw(e) => contains_any_perform(e),
        CoreExpr::While { cond, body } => contains_any_perform(cond) || contains_any_perform(body),
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_any_perform(body) || contains_any_perform(handler)
        }
        _ => false,
    }
}

pub(super) fn contains_uncaught_perform(expr: &CoreExpr, caught: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            !caught.contains(op) || args.iter().any(|a| contains_uncaught_perform(a, caught))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught.clone();
            for h in handlers {
                inner.insert(h.op.clone());
                if contains_uncaught_perform(&h.body, caught) {
                    return true;
                }
            }
            contains_uncaught_perform(body, &inner)
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_uncaught_perform(r, caught))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => contains_uncaught_perform(value, caught) || contains_uncaught_perform(body, caught),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_uncaught_perform(&b.value, caught))
                || contains_uncaught_perform(body, caught)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_uncaught_perform(e, caught)
        }
        CoreExpr::Throw(e) => contains_uncaught_perform(e, caught),
        CoreExpr::While { cond, body } => {
            contains_uncaught_perform(cond, caught) || contains_uncaught_perform(body, caught)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_uncaught_perform(body, caught) || contains_uncaught_perform(handler, caught)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(|a| contains_uncaught_perform(a, caught)),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_uncaught_perform(closure, caught)
                || args.iter().any(|a| contains_uncaught_perform(a, caught))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_uncaught_perform(cond, caught)
                || contains_uncaught_perform(then_br, caught)
                || contains_uncaught_perform(else_br, caught)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_uncaught_perform(scrutinee, caught)
                || alts
                    .iter()
                    .any(|a| contains_uncaught_perform(&a.body, caught))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_uncaught_perform(d, caught))
        }
        _ => false,
    }
}

pub(super) fn rename_var_in_expr(expr: CoreExpr, old: &str, new: &str) -> CoreExpr {
    if old == new {
        return expr;
    }
    match expr {
        CoreExpr::Var(v) => {
            if v == old {
                CoreExpr::Var(new.to_owned())
            } else {
                CoreExpr::Var(v)
            }
        }
        CoreExpr::Assume { pred, body } => {
            let new_pred = match pred {
                ConstraintPred::GtZero(v) => {
                    ConstraintPred::GtZero(if v == old { new.to_owned() } else { v })
                }
                ConstraintPred::GeZero(v) => {
                    ConstraintPred::GeZero(if v == old { new.to_owned() } else { v })
                }
                ConstraintPred::NeZero(v) => {
                    ConstraintPred::NeZero(if v == old { new.to_owned() } else { v })
                }
            };
            CoreExpr::Assume {
                pred: new_pred,
                body: Box::new(rename_var_in_expr(*body, old, new)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = rename_var_in_expr(*value, old, new);
            let new_body = if name == old {
                *body
            } else {
                rename_var_in_expr(*body, old, new)
            };
            CoreExpr::Let {
                name,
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
            if name == old {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body,
                }
            } else {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value: Box::new(rename_var_in_expr(*value, old, new)),
                    body: Box::new(rename_var_in_expr(*body, old, new)),
                }
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == old) {
                CoreExpr::LetRec { bindings, body }
            } else {
                CoreExpr::LetRec {
                    bindings: bindings
                        .into_iter()
                        .map(|b| CoreRecBinding {
                            name: b.name,
                            cycle_mode: b.cycle_mode,
                            value: rename_var_in_expr(b.value, old, new),
                        })
                        .collect(),
                    body: Box::new(rename_var_in_expr(*body, old, new)),
                }
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let new_body = if params.iter().any(|p| p == old) {
                *body
            } else {
                rename_var_in_expr(*body, old, new)
            };
            CoreExpr::Join {
                name,
                params,
                body: Box::new(new_body),
                cont: Box::new(rename_var_in_expr(*cont, old, new)),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_s = rename_var_in_expr(*scrutinee, old, new);
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let nb = if a.bindings.iter().any(|b| b == old) {
                        a.body
                    } else {
                        rename_var_in_expr(a.body, old, new)
                    };
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: nb,
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(rename_var_in_expr(*d, old, new)));
            CoreExpr::Case {
                scrutinee: Box::new(new_s),
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body: Box::new(rename_var_in_expr(*body, old, new)),
            handlers: handlers
                .into_iter()
                .map(|h| {
                    let nb = if h.params.iter().any(|p| p == old) {
                        h.body
                    } else {
                        rename_var_in_expr(h.body, old, new)
                    };
                    CoreHandler {
                        op: h.op,
                        params: h.params,
                        kind: h.kind,
                        body: nb,
                    }
                })
                .collect(),
            ret: ret.map(|(v, b)| {
                let nb = if v == old {
                    *b
                } else {
                    rename_var_in_expr(*b, old, new)
                };
                (v, Box::new(nb))
            }),
        },
        CoreExpr::While { cond, body } => CoreExpr::While {
            cond: Box::new(rename_var_in_expr(*cond, old, new)),
            body: Box::new(rename_var_in_expr(*body, old, new)),
        },
        CoreExpr::Throw(e) => CoreExpr::Throw(Box::new(rename_var_in_expr(*e, old, new))),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = rename_var_in_expr(*body, old, new);
            let new_handler = if catch_var == old {
                *handler
            } else {
                rename_var_in_expr(*handler, old, new)
            };
            CoreExpr::TryCatch {
                body: Box::new(new_body),
                catch_var,
                handler: Box::new(new_handler),
            }
        }
        other => map_expr_children(other, &mut |c| rename_var_in_expr(c, old, new)),
    }
}

pub(super) fn collect_handlers_and_ret_free_vars(
    handlers: &[CoreHandler],
    ret: &Option<(String, Box<CoreExpr>)>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for h in handlers {
        let mut hfv = BTreeSet::new();
        collect_free_vars(&h.body, &mut hfv);
        for p in &h.params {
            hfv.remove(p);
        }
        out.extend(hfv);
    }
    if let Some((v, rb)) = ret {
        let mut rfv = BTreeSet::new();
        collect_free_vars(rb, &mut rfv);
        rfv.remove(v);
        out.extend(rfv);
    }
    out
}

pub(super) fn bind_handler_params(
    params: &[String],
    args: Vec<CoreExpr>,
    mut body: CoreExpr,
    avoid_vars: &BTreeSet<String>,
    fresh: &mut usize,
) -> CoreExpr {
    let mut renamed_params = Vec::with_capacity(params.len());
    for p in params {
        if avoid_vars.contains(p) {
            let id = *fresh;
            *fresh += 1;
            let np = format!("{p}__hp_{id}");
            body = rename_var_in_expr(body, p, &np);
            renamed_params.push(np);
        } else {
            renamed_params.push(p.clone());
        }
    }
    let mut pairs: Vec<(String, CoreExpr)> = Vec::with_capacity(args.len());
    for (idx, a) in args.into_iter().enumerate() {
        if let Some(p) = renamed_params.get(idx) {
            pairs.push((p.clone(), a));
        } else {
            let id = *fresh;
            *fresh += 1;
            pairs.push((format!("_hunused_{id}"), a));
        }
    }
    for (p, a) in pairs.into_iter().rev() {
        let pur = infer_expr_purity(&a);
        body = CoreExpr::Let {
            name: p,
            value: Box::new(a),
            body: Box::new(body),
            purity: pur,
        };
    }
    body
}

pub(super) fn prepare_for_branch_dist(
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> (Vec<CoreHandler>, Option<(String, Box<CoreExpr>)>) {
    let lifted_ret = match ret {
        Some((rvar, rbody))
            if !matches!(&*rbody, CoreExpr::Var(v) if v == &rvar)
                && expr_node_count(&rbody) > 2 =>
        {
            let id = *fresh;
            *fresh += 1;
            let mut fv = BTreeSet::new();
            collect_free_vars(&rbody, &mut fv);
            fv.remove(&rvar);
            for tf in top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let ret_fn = format!("_kret_{id}");
            let mut params = caps.clone();
            params.push(rvar);
            let param_types = vec![ValType::Unknown; params.len()];
            top_fns.insert(ret_fn.clone());
            lifted.push(CoreFunc {
                name: ret_fn.clone(),
                is_pub: false,
                params,
                param_types,
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&rbody),
                body: *rbody,
            });
            let arg_var = format!("_krv_{id}");
            let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
            call_args.push(CoreExpr::Var(arg_var.clone()));
            Some((
                arg_var,
                Box::new(CoreExpr::App {
                    func: ret_fn,
                    args: call_args,
                    is_tail: false,
                }),
            ))
        }
        other => other,
    };

    let mut out_handlers = Vec::with_capacity(handlers.len());
    for h in handlers {
        if count_resumes(&h.body) == 0 && expr_node_count(&h.body) > 16 {
            let id = *fresh;
            *fresh += 1;
            let mut fv = BTreeSet::new();
            collect_free_vars(&h.body, &mut fv);
            for p in &h.params {
                fv.remove(p);
            }
            for tf in top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let h_fn = format!("_habort_{id}");
            let mut params = caps.clone();
            params.extend(h.params.iter().cloned());
            let param_types = vec![ValType::Unknown; params.len()];
            top_fns.insert(h_fn.clone());
            lifted.push(CoreFunc {
                name: h_fn.clone(),
                is_pub: false,
                params,
                param_types,
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&h.body),
                body: h.body.clone(),
            });
            let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
            call_args.extend(h.params.iter().cloned().map(CoreExpr::Var));
            out_handlers.push(CoreHandler {
                op: h.op.clone(),
                params: h.params.clone(),
                kind: h.kind,
                body: CoreExpr::App {
                    func: h_fn,
                    args: call_args,
                    is_tail: false,
                },
            });
        } else {
            out_handlers.push(h.clone());
        }
    }

    (out_handlers, lifted_ret)
}

pub(super) fn push_let_into_branch_expr(
    name: &str,
    value: CoreExpr,
    inner: CoreExpr,
    purity: Purity,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let cont_fn_call = if matches!(&inner, CoreExpr::Var(v) if v == name) {
        None
    } else {
        let id = *fresh;
        *fresh += 1;
        let mut fv = BTreeSet::new();
        collect_free_vars(&inner, &mut fv);
        fv.remove(name);
        for tf in top_fns.iter() {
            fv.remove(tf);
        }
        let caps: Vec<String> = fv.into_iter().collect();
        let fn_name = format!("_klet_{id}");
        let mut params = caps.clone();
        params.push(name.to_owned());
        let param_types = vec![ValType::Unknown; params.len()];
        top_fns.insert(fn_name.clone());
        lifted.push(CoreFunc {
            name: fn_name.clone(),
            is_pub: false,
            params,
            param_types,
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: infer_expr_purity(&inner),
            body: inner,
        });
        let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
        call_args.push(CoreExpr::Var(name.to_owned()));
        Some(CoreExpr::App {
            func: fn_name,
            args: call_args,
            is_tail: false,
        })
    };

    let wrap_arm = |arm: CoreExpr| -> CoreExpr {
        match &cont_fn_call {
            None => arm,
            Some(call_expr) => CoreExpr::Let {
                name: name.to_owned(),
                value: Box::new(arm),
                body: Box::new(call_expr.clone()),
                purity,
            },
        }
    };

    match value {
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => CoreExpr::If {
            cond,
            then_br: Box::new(wrap_arm(*then_br)),
            else_br: Box::new(wrap_arm(*else_br)),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let avoid = match &cont_fn_call {
                Some(c) => {
                    let mut fv = BTreeSet::new();
                    collect_free_vars(c, &mut fv);
                    fv.remove(name);
                    fv
                }
                None => BTreeSet::new(),
            };
            let new_alts = alts
                .into_iter()
                .map(|mut a| {
                    for b in &mut a.bindings {
                        if avoid.contains(b.as_str()) {
                            let id = *fresh;
                            *fresh += 1;
                            let nb = format!("{b}__hl_{id}");
                            a.body = rename_var_in_expr(a.body, b, &nb);
                            *b = nb;
                        }
                    }
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: wrap_arm(a.body),
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(wrap_arm(*d)));
            CoreExpr::Case {
                scrutinee,
                alts: new_alts,
                default: new_def,
            }
        }
        other => CoreExpr::Let {
            name: name.to_owned(),
            value: Box::new(other),
            body: Box::new(cont_fn_call.unwrap_or_else(|| CoreExpr::Var(name.to_owned()))),
            purity,
        },
    }
}

pub(super) fn lower_general_handle(
    mut body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    if !is_valid_single_shot_handle(handlers) {
        return CoreExpr::Handle {
            body: Box::new(body),
            handlers: handlers.to_vec(),
            ret,
        };
    }

    if contains_join(&body) {
        let mut scope = BTreeSet::new();
        collect_free_vars(&body, &mut scope);
        let mut joins_lifted = Vec::new();
        body = lift_joins_for_cps(body, &mut scope, fresh, &mut joins_lifted);
        for jf in &joins_lifted {
            top_fns.insert(jf.name.clone());
        }
        lifted.extend(joins_lifted);
    }

    if !contains_any_perform(&body) {
        return wrap_ret(body, ret);
    }

    match body {
        CoreExpr::Assume { pred, body: inner } => CoreExpr::Assume {
            pred,
            body: Box::new(lower_general_handle(
                *inner, handlers, ret, fresh, lifted, top_fns,
            )),
        },
        CoreExpr::Let {
            name,
            value,
            body: inner,
            purity,
        } => {
            if !contains_any_perform(&value) {
                let avoid = collect_handlers_and_ret_free_vars(handlers, &ret);
                let (out_name, out_inner) = if avoid.contains(&name) {
                    let id = *fresh;
                    *fresh += 1;
                    let nn = format!("{name}__hf_{id}");
                    let renamed = rename_var_in_expr(*inner, &name, &nn);
                    (nn, renamed)
                } else {
                    (name, *inner)
                };
                return CoreExpr::Let {
                    name: out_name,
                    value,
                    body: Box::new(lower_general_handle(
                        out_inner, handlers, ret, fresh, lifted, top_fns,
                    )),
                    purity,
                };
            }
            match *value {
                CoreExpr::Let {
                    name: n2,
                    value: v2,
                    body: b2,
                    purity: p2,
                } => {
                    let mut inner_fv = BTreeSet::new();
                    collect_free_vars(&inner, &mut inner_fv);
                    let (n2_out, b2_out) = if n2 == name || inner_fv.contains(&n2) {
                        let id = *fresh;
                        *fresh += 1;
                        let nn = format!("{n2}__ha_{id}");
                        let rb2 = rename_var_in_expr(*b2, &n2, &nn);
                        (nn, rb2)
                    } else {
                        (n2, *b2)
                    };
                    let reassociated = CoreExpr::Let {
                        name: n2_out,
                        value: v2,
                        body: Box::new(CoreExpr::Let {
                            name,
                            value: Box::new(b2_out),
                            body: inner,
                            purity,
                        }),
                        purity: p2,
                    };
                    lower_general_handle(reassociated, handlers, ret, fresh, lifted, top_fns)
                }
                CoreExpr::Assume {
                    pred,
                    body: v_inner,
                } => {
                    let reassociated = CoreExpr::Assume {
                        pred,
                        body: Box::new(CoreExpr::Let {
                            name,
                            value: v_inner,
                            body: inner,
                            purity,
                        }),
                    };
                    lower_general_handle(reassociated, handlers, ret, fresh, lifted, top_fns)
                }
                val @ (CoreExpr::If { .. } | CoreExpr::Case { .. })
                    if split_first_perform(&val, "_probe").is_none() =>
                {
                    let pushed = push_let_into_branch_expr(
                        &name, val, *inner, purity, fresh, lifted, top_fns,
                    );
                    lower_general_handle(pushed, handlers, ret, fresh, lifted, top_fns)
                }
                val => {
                    let rebuilt = CoreExpr::Let {
                        name,
                        value: Box::new(val),
                        body: inner,
                        purity,
                    };
                    lower_general_handle_split(rebuilt, handlers, ret, fresh, lifted, top_fns)
                }
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if contains_any_perform(&cond) {
                if split_first_perform(&cond, "_probe").is_none() {
                    let id = *fresh;
                    *fresh += 1;
                    let cv = format!("_hcond_{id}");
                    let lifted_if = CoreExpr::Let {
                        name: cv.clone(),
                        value: cond,
                        body: Box::new(CoreExpr::If {
                            cond: Box::new(CoreExpr::Var(cv)),
                            then_br,
                            else_br,
                        }),
                        purity: Purity::MutOrHostEffect,
                    };
                    return lower_general_handle(lifted_if, handlers, ret, fresh, lifted, top_fns);
                }
                return lower_general_handle_split(
                    CoreExpr::If {
                        cond,
                        then_br,
                        else_br,
                    },
                    handlers,
                    ret,
                    fresh,
                    lifted,
                    top_fns,
                );
            }
            let (h_owned, ret_tmpl) =
                prepare_for_branch_dist(handlers, ret, fresh, lifted, top_fns);
            CoreExpr::If {
                cond,
                then_br: Box::new(lower_general_handle(
                    *then_br,
                    &h_owned,
                    ret_tmpl.clone(),
                    fresh,
                    lifted,
                    top_fns,
                )),
                else_br: Box::new(lower_general_handle(
                    *else_br, &h_owned, ret_tmpl, fresh, lifted, top_fns,
                )),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if contains_any_perform(&scrutinee) {
                if split_first_perform(&scrutinee, "_probe").is_none() {
                    let id = *fresh;
                    *fresh += 1;
                    let sv = format!("_hscrut_{id}");
                    let lifted_case = CoreExpr::Let {
                        name: sv.clone(),
                        value: scrutinee,
                        body: Box::new(CoreExpr::Case {
                            scrutinee: Box::new(CoreExpr::Var(sv)),
                            alts,
                            default,
                        }),
                        purity: Purity::MutOrHostEffect,
                    };
                    return lower_general_handle(
                        lifted_case,
                        handlers,
                        ret,
                        fresh,
                        lifted,
                        top_fns,
                    );
                }
                return lower_general_handle_split(
                    CoreExpr::Case {
                        scrutinee,
                        alts,
                        default,
                    },
                    handlers,
                    ret,
                    fresh,
                    lifted,
                    top_fns,
                );
            }
            let (h_owned, ret_tmpl) =
                prepare_for_branch_dist(handlers, ret, fresh, lifted, top_fns);
            let avoid = collect_handlers_and_ret_free_vars(&h_owned, &ret_tmpl);
            let new_alts = alts
                .into_iter()
                .map(|mut alt| {
                    for b in &mut alt.bindings {
                        if avoid.contains(b.as_str()) {
                            let id = *fresh;
                            *fresh += 1;
                            let nb = format!("{b}__hc_{id}");
                            alt.body = rename_var_in_expr(alt.body, b, &nb);
                            *b = nb;
                        }
                    }
                    CoreAlt {
                        tag: alt.tag,
                        ctor_name: alt.ctor_name,
                        bindings: alt.bindings,
                        body: lower_general_handle(
                            alt.body,
                            &h_owned,
                            ret_tmpl.clone(),
                            fresh,
                            lifted,
                            top_fns,
                        ),
                    }
                })
                .collect();
            let new_def = default.map(|d| {
                Box::new(lower_general_handle(
                    *d, &h_owned, ret_tmpl, fresh, lifted, top_fns,
                ))
            });
            CoreExpr::Case {
                scrutinee,
                alts: new_alts,
                default: new_def,
            }
        }
        other => lower_general_handle_split(other, handlers, ret, fresh, lifted, top_fns),
    }
}

pub(super) fn lower_general_handle_split(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let k_param = format!("_karg_{id}");
    let Some((eff, op, args, cont_body)) = split_first_perform(&body, &k_param) else {
        return match lift_first_nested_effect_subexpr(body, fresh) {
            Ok(normalized) => {
                lower_general_handle(normalized, handlers, ret, fresh, lifted, top_fns)
            }
            Err(orig_body) => wrap_ret(orig_body, ret),
        };
    };

    let Some(h) = handlers.iter().find(|h| h.op == op) else {
        return CoreExpr::Let {
            name: k_param,
            value: Box::new(CoreExpr::Perform { eff, op, args }),
            body: Box::new(lower_general_handle(
                cont_body, handlers, ret, fresh, lifted, top_fns,
            )),
            purity: Purity::MutOrHostEffect,
        };
    };

    if count_resumes(&h.body) == 0 {
        return bind_handler_params(&h.params, args, h.body.clone(), &BTreeSet::new(), fresh);
    }

    let cont_final = lower_general_handle(cont_body, handlers, ret, fresh, lifted, top_fns);

    let mut free_vars = BTreeSet::new();
    collect_free_vars(&cont_final, &mut free_vars);
    free_vars.remove(&k_param);
    for tf in top_fns.iter() {
        free_vars.remove(tf);
    }
    let captures: Vec<String> = free_vars.into_iter().collect();

    let cont_fn_name = format!("_kcont_{id}");
    let mut cont_params = captures.clone();
    cont_params.push(k_param);
    let cont_param_types = vec![ValType::Unknown; cont_params.len()];
    top_fns.insert(cont_fn_name.clone());
    lifted.push(CoreFunc {
        name: cont_fn_name.clone(),
        is_pub: false,
        params: cont_params,
        param_types: cont_param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&cont_final),
        body: cont_final,
    });

    let cap_set: BTreeSet<String> = captures.iter().cloned().collect();
    let cap_exprs: Vec<CoreExpr> = captures.into_iter().map(CoreExpr::Var).collect();
    let h_body = replace_resume_with_cont(h.body.clone(), &cont_fn_name, &cap_exprs);
    bind_handler_params(&h.params, args, h_body, &cap_set, fresh)
}

pub(super) fn lift_first_nested_effect_subexpr(
    expr: CoreExpr,
    fresh: &mut usize,
) -> Result<CoreExpr, CoreExpr> {
    fn pull_sub(sub: &CoreExpr) -> bool {
        contains_any_perform(sub) && split_first_perform(sub, "_probe").is_none()
    }
    fn wrap_let(
        sub: CoreExpr,
        fresh: &mut usize,
        rebuild: impl FnOnce(CoreExpr) -> CoreExpr,
    ) -> CoreExpr {
        let id = *fresh;
        *fresh += 1;
        let v = format!("_hsub_{id}");
        CoreExpr::Let {
            name: v.clone(),
            value: Box::new(sub),
            body: Box::new(rebuild(CoreExpr::Var(v))),
            purity: Purity::MutOrHostEffect,
        }
    }
    fn pull_from_vec(
        mut items: Vec<CoreExpr>,
        fresh: &mut usize,
        rebuild: impl FnOnce(Vec<CoreExpr>) -> CoreExpr,
    ) -> Result<CoreExpr, CoreExpr> {
        let Some(pos) = items.iter().position(pull_sub) else {
            return Err(rebuild(items));
        };
        let id = *fresh;
        *fresh += 1;
        let v = format!("_hsub_{id}");
        let sub = std::mem::replace(&mut items[pos], CoreExpr::Var(v.clone()));
        Ok(CoreExpr::Let {
            name: v,
            value: Box::new(sub),
            body: Box::new(rebuild(items)),
            purity: Purity::MutOrHostEffect,
        })
    }

    match expr {
        CoreExpr::HostCall { eff, op, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::HostCall { eff, op, args: a })
        }
        CoreExpr::Perform { eff, op, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::Perform { eff, op, args: a })
        }
        CoreExpr::Prim { op, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::Prim { op, args: a })
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => pull_from_vec(fields, fresh, |f| CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields: f,
        }),
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => pull_from_vec(args, fresh, |a| CoreExpr::App {
            func,
            args: a,
            is_tail,
        }),
        CoreExpr::BuiltinCall { name, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::BuiltinCall { name, args: a })
        }
        CoreExpr::Closure { func, captures } => {
            pull_from_vec(captures, fresh, |c| CoreExpr::Closure { func, captures: c })
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if pull_sub(&closure) {
                Ok(wrap_let(*closure, fresh, |c| CoreExpr::CallClosure {
                    closure: Box::new(c),
                    args,
                    is_tail,
                }))
            } else {
                pull_from_vec(args, fresh, |a| CoreExpr::CallClosure {
                    closure,
                    args: a,
                    is_tail,
                })
            }
        }
        CoreExpr::Force(inner) => {
            if contains_any_perform(&inner) {
                Ok(wrap_let(*inner, fresh, |c| CoreExpr::Force(Box::new(c))))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => match lift_first_nested_effect_subexpr(*value, fresh) {
            Ok(new_val) => Ok(CoreExpr::Let {
                name,
                value: Box::new(new_val),
                body,
                purity,
            }),
            Err(orig_val) => Err(CoreExpr::Let {
                name,
                value: Box::new(orig_val),
                body,
                purity,
            }),
        },
        other => Err(other),
    }
}

pub(super) type SplitPerform = (Option<String>, String, Vec<CoreExpr>, CoreExpr);

pub(super) fn split_perform_in_vec(
    items: &[CoreExpr],
    hole_var: &str,
) -> Option<(usize, SplitPerform)> {
    for (idx, item) in items.iter().enumerate() {
        if let Some(res) = split_first_perform(item, hole_var) {
            return Some((idx, res));
        }
    }
    None
}

pub(super) fn is_trivial_pure_for_let(expr: &CoreExpr) -> bool {
    matches!(
        expr,
        CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::UnitLit
            | CoreExpr::Erased
    )
}

pub(super) fn split_first_perform(expr: &CoreExpr, hole_var: &str) -> Option<SplitPerform> {
    match expr {
        CoreExpr::HostCall { eff, op, args } => {
            let (idx, (ieff, iop, iargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                ieff,
                iop,
                iargs,
                CoreExpr::HostCall {
                    eff: eff.clone(),
                    op: op.clone(),
                    args: new_args,
                },
            ))
        }
        CoreExpr::Perform { eff, op, args } => {
            if let Some((idx, (ieff, iop, iargs, new_a))) = split_perform_in_vec(args, hole_var) {
                let mut new_args = args.clone();
                new_args[idx] = new_a;
                return Some((
                    ieff,
                    iop,
                    iargs,
                    CoreExpr::Perform {
                        eff: eff.clone(),
                        op: op.clone(),
                        args: new_args,
                    },
                ));
            }
            Some((
                eff.clone(),
                op.clone(),
                args.clone(),
                CoreExpr::Var(hole_var.to_owned()),
            ))
        }
        CoreExpr::Prim { op, args } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Prim {
                    op: *op,
                    args: new_args,
                },
            ))
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            let (idx, (eff, pop, pargs, new_f)) = split_perform_in_vec(fields, hole_var)?;
            let mut new_fields = fields.clone();
            new_fields[idx] = new_f;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::MakeCon {
                    tag: *tag,
                    ctor_name: ctor_name.clone(),
                    fields: new_fields,
                },
            ))
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::App {
                    func: func.clone(),
                    args: new_args,
                    is_tail: *is_tail,
                },
            ))
        }
        CoreExpr::BuiltinCall { name, args } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::BuiltinCall {
                    name: name.clone(),
                    args: new_args,
                },
            ))
        }
        CoreExpr::Closure { func, captures } => {
            let (idx, (eff, pop, pargs, new_c)) = split_perform_in_vec(captures, hole_var)?;
            let mut new_caps = captures.clone();
            new_caps[idx] = new_c;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Closure {
                    func: func.clone(),
                    captures: new_caps,
                },
            ))
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if let Some((eff, pop, pargs, new_c)) = split_first_perform(closure, hole_var) {
                return Some((
                    eff,
                    pop,
                    pargs,
                    CoreExpr::CallClosure {
                        closure: Box::new(new_c),
                        args: args.clone(),
                        is_tail: *is_tail,
                    },
                ));
            }
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::CallClosure {
                    closure: closure.clone(),
                    args: new_args,
                    is_tail: *is_tail,
                },
            ))
        }
        CoreExpr::Force(inner) => {
            let (eff, pop, pargs, new_i) = split_first_perform(inner, hole_var)?;
            Some((eff, pop, pargs, CoreExpr::Force(Box::new(new_i))))
        }
        CoreExpr::Assume { pred, body } => {
            let (eff, pop, pargs, new_b) = split_first_perform(body, hole_var)?;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Assume {
                    pred: pred.clone(),
                    body: Box::new(new_b),
                },
            ))
        }
        CoreExpr::Resume(inner) => {
            let (eff, pop, pargs, new_i) = split_first_perform(inner, hole_var)?;
            Some((eff, pop, pargs, CoreExpr::Resume(Box::new(new_i))))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let (eff, op, args, new_cond) = split_first_perform(cond, hole_var)?;
            Some((
                eff,
                op,
                args,
                CoreExpr::If {
                    cond: Box::new(new_cond),
                    then_br: then_br.clone(),
                    else_br: else_br.clone(),
                },
            ))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let (eff, op, args, new_s) = split_first_perform(scrutinee, hole_var)?;
            Some((
                eff,
                op,
                args,
                CoreExpr::Case {
                    scrutinee: Box::new(new_s),
                    alts: alts.clone(),
                    default: default.clone(),
                },
            ))
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if let Some((eff, op, args, new_val)) = split_first_perform(value, hole_var) {
                return Some((
                    eff,
                    op,
                    args,
                    CoreExpr::Let {
                        name: name.clone(),
                        value: Box::new(new_val),
                        body: body.clone(),
                        purity: *purity,
                    },
                ));
            }
            if !contains_any_perform(value) && is_trivial_pure_for_let(value) {
                let (eff, op, args, new_body) = split_first_perform(body, hole_var)?;
                return Some((
                    eff,
                    op,
                    args,
                    CoreExpr::Let {
                        name: name.clone(),
                        value: value.clone(),
                        body: Box::new(new_body),
                        purity: *purity,
                    },
                ));
            }
            None
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let (eff, op, args, new_body) = split_first_perform(body, hole_var)?;
            Some((
                eff,
                op,
                args,
                CoreExpr::LetThunk {
                    name: name.clone(),
                    cycle_mode: *cycle_mode,
                    value: value.clone(),
                    body: Box::new(new_body),
                },
            ))
        }
        _ => None,
    }
}

pub(super) fn replace_resume_with_cont(
    expr: CoreExpr,
    cont_fn: &str,
    captures: &[CoreExpr],
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Resume(arg) => {
            let mut call_args = captures.to_vec();
            call_args.push(*arg);
            CoreExpr::App {
                func: cont_fn.to_owned(),
                args: call_args,
                is_tail: false,
            }
        }
        other => other,
    })
}

pub(super) fn ensure_eff_runtime_helpers(
    lifted: &mut Vec<CoreFunc>,
    ctors: &mut BTreeMap<String, CtorInfo>,
) {
    crate::builtins::insert_ctor(
        ctors,
        None,
        "__EffDone",
        TAG_EFF_DONE,
        &["val"],
        &[ValType::Unknown],
    );
    crate::builtins::insert_ctor(
        ctors,
        None,
        "__EffYield",
        TAG_EFF_YIELD,
        &["op_id", "args", "cont"],
        &[ValType::Scalar, ValType::Unknown, ValType::HeapPtr],
    );

    if !lifted.iter().any(|f| f.name == "__eff_id") {
        lifted.push(CoreFunc {
            name: "__eff_id".to_owned(),
            is_pub: false,
            params: vec!["__eff_v".to_owned()],
            param_types: vec![ValType::Unknown],
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body: CoreExpr::MakeCon {
                tag: TAG_EFF_DONE,
                ctor_name: "__EffDone".to_owned(),
                fields: vec![CoreExpr::Var("__eff_v".to_owned())],
            },
        });
    }

    if !lifted.iter().any(|f| f.name == "__eff_bind") {
        let bind_body = CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var("__eff_b".to_owned())),
            alts: vec![
                CoreAlt {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    bindings: vec!["__eff_val".to_owned()],
                    body: CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var("__eff_k".to_owned())),
                        args: vec![CoreExpr::Var("__eff_val".to_owned())],
                        is_tail: true,
                    },
                },
                CoreAlt {
                    tag: TAG_EFF_YIELD,
                    ctor_name: "__EffYield".to_owned(),
                    bindings: vec![
                        "__eff_op".to_owned(),
                        "__eff_args".to_owned(),
                        "__eff_kin".to_owned(),
                    ],
                    body: CoreExpr::MakeCon {
                        tag: TAG_EFF_YIELD,
                        ctor_name: "__EffYield".to_owned(),
                        fields: vec![
                            CoreExpr::Var("__eff_op".to_owned()),
                            CoreExpr::Var("__eff_args".to_owned()),
                            CoreExpr::Closure {
                                func: "__eff_compose".to_owned(),
                                captures: vec![
                                    CoreExpr::Var("__eff_kin".to_owned()),
                                    CoreExpr::Var("__eff_k".to_owned()),
                                ],
                            },
                        ],
                    },
                },
            ],
            default: None,
        };
        lifted.push(CoreFunc {
            name: "__eff_bind".to_owned(),
            is_pub: false,
            params: vec!["__eff_b".to_owned(), "__eff_k".to_owned()],
            param_types: vec![ValType::HeapPtr, ValType::HeapPtr],
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: bind_body,
        });
    }

    if !lifted.iter().any(|f| f.name == "__eff_compose") {
        let comp_body = CoreExpr::Let {
            name: "__eff_next".to_owned(),
            value: Box::new(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var("__eff_kin".to_owned())),
                args: vec![CoreExpr::Var("__eff_rv".to_owned())],
                is_tail: false,
            }),
            body: Box::new(CoreExpr::App {
                func: "__eff_bind".to_owned(),
                args: vec![
                    CoreExpr::Var("__eff_next".to_owned()),
                    CoreExpr::Var("__eff_k".to_owned()),
                ],
                is_tail: true,
            }),
            purity: Purity::PartialPure,
        };
        lifted.push(CoreFunc {
            name: "__eff_compose".to_owned(),
            is_pub: false,
            params: vec![
                "__eff_kin".to_owned(),
                "__eff_k".to_owned(),
                "__eff_rv".to_owned(),
            ],
            param_types: vec![ValType::HeapPtr, ValType::HeapPtr, ValType::Unknown],
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: comp_body,
        });
    }
}

pub(super) fn expr_needs_bounce(
    expr: &CoreExpr,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args.iter().any(has_control_ops),
        CoreExpr::Perform { .. } => true,
        CoreExpr::App { func, args, .. } => {
            bounce_funcs.contains(func)
                || args
                    .iter()
                    .any(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_needs_bounce(closure, bounce_funcs, has_bounce_closures)
                || args
                    .iter()
                    .any(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_needs_bounce(value, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| expr_needs_bounce(&b.value, bounce_funcs, has_bounce_closures))
                || expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_needs_bounce(e, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures)),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_needs_bounce(cond, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(then_br, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(else_br, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_needs_bounce(scrutinee, bounce_funcs, has_bounce_closures)
                || alts
                    .iter()
                    .any(|a| expr_needs_bounce(&a.body, bounce_funcs, has_bounce_closures))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_needs_bounce(d, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
                || handlers
                    .iter()
                    .any(|h| expr_needs_bounce(&h.body, bounce_funcs, has_bounce_closures))
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| expr_needs_bounce(r, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Throw(e) => expr_needs_bounce(e, bounce_funcs, has_bounce_closures),
        CoreExpr::While { cond, body } => {
            expr_needs_bounce(cond, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(handler, bounce_funcs, has_bounce_closures)
        }
        _ => false,
    }
}

pub(super) struct BounceCtx<'a> {
    bounce_funcs: &'a mut BTreeSet<String>,
    handle_dispatch_funcs: &'a BTreeSet<String>,
    op_ids: &'a BTreeMap<String, i64>,
    has_bounce_closures: bool,
    top_fns: &'a mut BTreeSet<String>,
}

pub(super) fn bounce_transform_expr(
    expr: CoreExpr,
    ctx: &mut BounceCtx<'_>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    if !expr_needs_bounce(&expr, ctx.bounce_funcs, ctx.has_bounce_closures) {
        return CoreExpr::MakeCon {
            tag: TAG_EFF_DONE,
            ctor_name: "__EffDone".to_owned(),
            fields: vec![expr],
        };
    }

    match expr {
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
        },
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if !expr_needs_bounce(&value, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
                    purity,
                }
            } else {
                let lhs = bounce_transform_expr(*value, ctx, fresh, lifted);
                bind_bounce(lhs, name, *body, ctx, fresh, lifted)
            }
        }
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings: bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: bounce_transform_expr(b.value, ctx, fresh, lifted),
                })
                .collect(),
            body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
        },
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            if !expr_needs_bounce(&value, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
                }
            } else {
                let lhs = bounce_transform_expr(*value, ctx, fresh, lifted);
                bind_bounce(lhs, name, *body, ctx, fresh, lifted)
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if !expr_needs_bounce(&cond, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::If {
                    cond,
                    then_br: Box::new(bounce_transform_expr(*then_br, ctx, fresh, lifted)),
                    else_br: Box::new(bounce_transform_expr(*else_br, ctx, fresh, lifted)),
                }
            } else {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let lhs = bounce_transform_expr(*cond, ctx, fresh, lifted);
                bind_bounce(
                    lhs,
                    hole.clone(),
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::Var(hole)),
                        then_br,
                        else_br,
                    },
                    ctx,
                    fresh,
                    lifted,
                )
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if !expr_needs_bounce(&scrutinee, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::Case {
                    scrutinee,
                    alts: alts
                        .into_iter()
                        .map(|a| CoreAlt {
                            tag: a.tag,
                            ctor_name: a.ctor_name,
                            bindings: a.bindings,
                            body: bounce_transform_expr(a.body, ctx, fresh, lifted),
                        })
                        .collect(),
                    default: default
                        .map(|d| Box::new(bounce_transform_expr(*d, ctx, fresh, lifted))),
                }
            } else {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let lhs = bounce_transform_expr(*scrutinee, ctx, fresh, lifted);
                bind_bounce(
                    lhs,
                    hole.clone(),
                    CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(hole)),
                        alts,
                        default,
                    },
                    ctx,
                    fresh,
                    lifted,
                )
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => CoreExpr::Join {
            name,
            params,
            body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
            cont: Box::new(bounce_transform_expr(*cont, ctx, fresh, lifted)),
        },
        CoreExpr::HostCall { eff, op, args } => {
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::HostCall {
                        eff,
                        op,
                        args: new_args,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            CoreExpr::HostCall {
                eff,
                op,
                args: args
                    .into_iter()
                    .map(|a| bounce_transform_expr(a, ctx, fresh, lifted))
                    .collect(),
            }
        }
        CoreExpr::Perform { eff, op, args } => {
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::Perform {
                        eff,
                        op,
                        args: new_args,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            let Some(&op_id) = ctx.op_ids.get(&op) else {
                return CoreExpr::Perform { eff, op, args };
            };
            let args_pack = match args.len() {
                0 => CoreExpr::IntLit(0),
                1 => args.into_iter().next().unwrap_or(CoreExpr::IntLit(0)),
                _ => CoreExpr::MakeCon {
                    tag: TAG_EFF_ARGS,
                    ctor_name: "__EffArgs".to_owned(),
                    fields: args,
                },
            };
            CoreExpr::MakeCon {
                tag: TAG_EFF_YIELD,
                ctor_name: "__EffYield".to_owned(),
                fields: vec![
                    CoreExpr::IntLit(op_id),
                    args_pack,
                    CoreExpr::Closure {
                        func: "__eff_id".to_owned(),
                        captures: Vec::new(),
                    },
                ],
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if ctx.handle_dispatch_funcs.contains(&func) {
                return if ctx.bounce_funcs.contains(&func) {
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }
                } else {
                    CoreExpr::MakeCon {
                        tag: TAG_EFF_DONE,
                        ctor_name: "__EffDone".to_owned(),
                        fields: vec![CoreExpr::App {
                            func,
                            args,
                            is_tail,
                        }],
                    }
                };
            }
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::App {
                        func,
                        args: new_args,
                        is_tail,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            if ctx.bounce_funcs.contains(&func) {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            } else {
                CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    fields: vec![CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }],
                }
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if expr_needs_bounce(&closure, ctx.bounce_funcs, ctx.has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let lhs = bounce_transform_expr(*closure, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole.clone(),
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(hole)),
                        args,
                        is_tail,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::CallClosure {
                        closure,
                        args: new_args,
                        is_tail,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            if ctx.has_bounce_closures {
                CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail,
                }
            } else {
                CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    fields: vec![CoreExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    }],
                }
            }
        }
        CoreExpr::Throw(e) => {
            let id = *fresh;
            *fresh += 1;
            let hole = format!("__eff_h_{id}");
            let lhs = bounce_transform_expr(*e, ctx, fresh, lifted);
            bind_bounce(
                lhs,
                hole.clone(),
                CoreExpr::Throw(Box::new(CoreExpr::Var(hole))),
                ctx,
                fresh,
                lifted,
            )
        }
        CoreExpr::While { cond, body } => {
            let mut fv = BTreeSet::new();
            collect_free_vars(&cond, &mut fv);
            collect_free_vars(&body, &mut fv);
            for tf in ctx.top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let cap_exprs: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();

            let id = *fresh;
            *fresh += 1;
            let while_fn = format!("__eff_while_{id}");
            ctx.bounce_funcs.insert(while_fn.clone());
            ctx.top_fns.insert(while_fn.clone());

            let loop_raw = CoreExpr::If {
                cond,
                then_br: Box::new(CoreExpr::Let {
                    name: format!("__eff_wu_{id}"),
                    value: body,
                    body: Box::new(CoreExpr::App {
                        func: while_fn.clone(),
                        args: cap_exprs.clone(),
                        is_tail: true,
                    }),
                    purity: Purity::PartialPure,
                }),
                else_br: Box::new(CoreExpr::UnitLit),
            };
            let loop_bounce = bounce_transform_expr(loop_raw, ctx, fresh, lifted);
            let param_types = vec![ValType::Unknown; caps.len()];
            lifted.push(CoreFunc {
                name: while_fn.clone(),
                is_pub: false,
                params: caps,
                param_types,
                ret_type: ValType::HeapPtr,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&loop_bounce),
                body: loop_bounce,
            });
            CoreExpr::App {
                func: while_fn,
                args: cap_exprs,
                is_tail: false,
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let body_bounce = bounce_transform_expr(*body, ctx, fresh, lifted);
            let handler_bounce = bounce_transform_expr(*handler, ctx, fresh, lifted);
            let mut fv = BTreeSet::new();
            collect_free_vars(&handler_bounce, &mut fv);
            fv.remove(&catch_var);
            for tf in ctx.top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let cap_exprs: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();

            let id = *fresh;
            *fresh += 1;
            let guard_fn = format!("__eff_try_guard_{id}");
            let cont_fn = format!("__eff_try_cont_{id}");
            ctx.top_fns.insert(guard_fn.clone());
            ctx.top_fns.insert(cont_fn.clone());

            let b_var = format!("__eff_tb_{id}");
            let dv = format!("__eff_td_{id}");
            let opv = format!("__eff_top_{id}");
            let argv = format!("__eff_targs_{id}");
            let kinv = format!("__eff_tkin_{id}");
            let rvv = format!("__eff_trv_{id}");

            let mut cont_caps = cap_exprs.clone();
            cont_caps.push(CoreExpr::Var(kinv.clone()));

            let guard_body = CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(b_var.clone())),
                alts: vec![
                    CoreAlt {
                        tag: TAG_EFF_DONE,
                        ctor_name: "__EffDone".to_owned(),
                        bindings: vec![dv.clone()],
                        body: CoreExpr::MakeCon {
                            tag: TAG_EFF_DONE,
                            ctor_name: "__EffDone".to_owned(),
                            fields: vec![CoreExpr::Var(dv)],
                        },
                    },
                    CoreAlt {
                        tag: TAG_EFF_YIELD,
                        ctor_name: "__EffYield".to_owned(),
                        bindings: vec![opv.clone(), argv.clone(), kinv.clone()],
                        body: CoreExpr::MakeCon {
                            tag: TAG_EFF_YIELD,
                            ctor_name: "__EffYield".to_owned(),
                            fields: vec![
                                CoreExpr::Var(opv),
                                CoreExpr::Var(argv),
                                CoreExpr::Closure {
                                    func: cont_fn.clone(),
                                    captures: cont_caps,
                                },
                            ],
                        },
                    },
                ],
                default: None,
            };
            let mut guard_params = caps.clone();
            guard_params.push(b_var);
            let mut guard_param_types = vec![ValType::Unknown; guard_params.len()];
            if let Some(last) = guard_param_types.last_mut() {
                *last = ValType::HeapPtr;
            }
            lifted.push(CoreFunc {
                name: guard_fn.clone(),
                is_pub: false,
                params: guard_params,
                param_types: guard_param_types,
                ret_type: ValType::HeapPtr,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&guard_body),
                body: guard_body,
            });

            let mut cont_call_args = cap_exprs.clone();
            cont_call_args.push(CoreExpr::TryCatch {
                body: Box::new(CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(kinv.clone())),
                    args: vec![CoreExpr::Var(rvv.clone())],
                    is_tail: false,
                }),
                catch_var: catch_var.clone(),
                handler: Box::new(handler_bounce.clone()),
            });
            let cont_body = CoreExpr::App {
                func: guard_fn.clone(),
                args: cont_call_args,
                is_tail: true,
            };
            let mut cont_params = caps;
            cont_params.push(kinv);
            cont_params.push(rvv);
            let cont_param_types = vec![ValType::Unknown; cont_params.len()];
            lifted.push(CoreFunc {
                name: cont_fn,
                is_pub: false,
                params: cont_params,
                param_types: cont_param_types,
                ret_type: ValType::HeapPtr,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&cont_body),
                body: cont_body,
            });

            let mut init_args = cap_exprs;
            init_args.push(CoreExpr::TryCatch {
                body: Box::new(body_bounce),
                catch_var,
                handler: Box::new(handler_bounce),
            });
            CoreExpr::App {
                func: guard_fn,
                args: init_args,
                is_tail: false,
            }
        }
        other => {
            match split_first_bounce_subexpr(
                other,
                ctx.bounce_funcs,
                ctx.has_bounce_closures,
                fresh,
            ) {
                Ok((sub, (hole, residual_expr))) => {
                    let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                    bind_bounce(lhs, hole, residual_expr, ctx, fresh, lifted)
                }
                Err(unsplit) => CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    fields: vec![unsplit],
                },
            }
        }
    }
}

pub(super) fn split_first_bounce_subexpr(
    expr: CoreExpr,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
    fresh: &mut usize,
) -> Result<(CoreExpr, (String, CoreExpr)), CoreExpr> {
    let pick = |items: Vec<CoreExpr>,
                rebuild: &dyn Fn(Vec<CoreExpr>) -> CoreExpr,
                fresh: &mut usize|
     -> Result<(CoreExpr, (String, CoreExpr)), CoreExpr> {
        let Some(pos) = items
            .iter()
            .position(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures))
        else {
            return Err(rebuild(items));
        };
        let id = *fresh;
        *fresh += 1;
        let hole = format!("__eff_h_{id}");
        let mut new_items = items;
        let sub = std::mem::replace(&mut new_items[pos], CoreExpr::Var(hole.clone()));
        Ok((sub, (hole, rebuild(new_items))))
    };

    match expr {
        CoreExpr::Prim { op, args } => pick(args, &|a| CoreExpr::Prim { op, args: a }, fresh),
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => pick(
            fields,
            &|f| CoreExpr::MakeCon {
                tag,
                ctor_name: ctor_name.clone(),
                fields: f,
            },
            fresh,
        ),
        CoreExpr::BuiltinCall { name, args } => pick(
            args,
            &|a| CoreExpr::BuiltinCall {
                name: name.clone(),
                args: a,
            },
            fresh,
        ),
        CoreExpr::Closure { func, captures } => pick(
            captures,
            &|c| CoreExpr::Closure {
                func: func.clone(),
                captures: c,
            },
            fresh,
        ),
        CoreExpr::Jump { name, args } => pick(
            args,
            &|a| CoreExpr::Jump {
                name: name.clone(),
                args: a,
            },
            fresh,
        ),
        CoreExpr::Force(inner) => {
            if expr_needs_bounce(&inner, bounce_funcs, has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                Ok((
                    *inner,
                    (hole.clone(), CoreExpr::Force(Box::new(CoreExpr::Var(hole)))),
                ))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Resume(inner) => {
            if expr_needs_bounce(&inner, bounce_funcs, has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                Ok((
                    *inner,
                    (
                        hole.clone(),
                        CoreExpr::Resume(Box::new(CoreExpr::Var(hole))),
                    ),
                ))
            } else {
                Err(CoreExpr::Resume(inner))
            }
        }
        other => Err(other),
    }
}

pub(super) fn bind_bounce(
    lhs_bounce: CoreExpr,
    var: String,
    rhs: CoreExpr,
    ctx: &mut BounceCtx<'_>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    let rhs_bounce = bounce_transform_expr(rhs, ctx, fresh, lifted);
    let mut fv = BTreeSet::new();
    collect_free_vars(&rhs_bounce, &mut fv);
    fv.remove(&var);
    for tf in ctx.top_fns.iter() {
        fv.remove(tf);
    }
    let caps: Vec<String> = fv.into_iter().collect();

    let id = *fresh;
    *fresh += 1;
    let k_fn = format!("__eff_k_{id}");
    let mut params = caps.clone();
    params.push(var);
    let param_types = vec![ValType::Unknown; params.len()];
    lifted.push(CoreFunc {
        name: k_fn.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&rhs_bounce),
        body: rhs_bounce,
    });

    let k_clo = CoreExpr::Closure {
        func: k_fn,
        captures: caps.into_iter().map(CoreExpr::Var).collect(),
    };
    CoreExpr::App {
        func: "__eff_bind".to_owned(),
        args: vec![lhs_bounce, k_clo],
        is_tail: false,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_handle_on_bounce(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    returns_bounce: bool,
    has_bounce_closures: bool,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    bounce_returning_funcs: &mut BTreeSet<String>,
    handle_dispatch_funcs: &mut BTreeSet<String>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let handle_fn = format!("__eff_handle_{id}");
    top_fns.insert(handle_fn.clone());
    handle_dispatch_funcs.insert(handle_fn.clone());
    if returns_bounce {
        bounce_returning_funcs.insert(handle_fn.clone());
    }

    let body_bounce = {
        let mut bctx = BounceCtx {
            bounce_funcs: bounce_returning_funcs,
            handle_dispatch_funcs,
            op_ids: &info.op_ids,
            has_bounce_closures,
            top_fns,
        };
        bounce_transform_expr(body, &mut bctx, fresh, lifted)
    };

    let mut fv = collect_handlers_and_ret_free_vars(handlers, &ret);
    for tf in top_fns.iter() {
        fv.remove(tf);
    }
    let caps: Vec<String> = fv.into_iter().collect();
    let cap_set: BTreeSet<String> = caps.iter().cloned().collect();
    let cap_exprs: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();

    let bounce_var = format!("__eff_hb_{id}");
    let done_var = format!("__eff_hd_{id}");
    let op_var = format!("__eff_hop_{id}");
    let args_var = format!("__eff_hargs_{id}");
    let k_var = format!("__eff_hk_{id}");

    let done_raw = wrap_ret(CoreExpr::Var(done_var.clone()), ret);
    let done_branch = if returns_bounce {
        let mut bctx = BounceCtx {
            bounce_funcs: bounce_returning_funcs,
            handle_dispatch_funcs,
            op_ids: &info.op_ids,
            has_bounce_closures,
            top_fns,
        };
        bounce_transform_expr(done_raw, &mut bctx, fresh, lifted)
    } else {
        done_raw
    };

    let mut yield_branch = if returns_bounce {
        let rid = *fresh;
        *fresh += 1;
        let rehandle_fn = format!("__eff_rehandle_{rid}");
        let rk = format!("__eff_rk_{rid}");
        let rv = format!("__eff_rv_{rid}");
        let mut rparams = caps.clone();
        rparams.push(rk.clone());
        rparams.push(rv.clone());
        let mut rcall_args = cap_exprs.clone();
        rcall_args.push(CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(rk)),
            args: vec![CoreExpr::Var(rv)],
            is_tail: false,
        });
        let rbody = CoreExpr::App {
            func: handle_fn.clone(),
            args: rcall_args,
            is_tail: true,
        };
        let rparam_types = vec![ValType::Unknown; rparams.len()];
        top_fns.insert(rehandle_fn.clone());
        lifted.push(CoreFunc {
            name: rehandle_fn.clone(),
            is_pub: false,
            params: rparams,
            param_types: rparam_types,
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: rbody,
        });
        let mut rcaps = cap_exprs.clone();
        rcaps.push(CoreExpr::Var(k_var.clone()));
        CoreExpr::MakeCon {
            tag: TAG_EFF_YIELD,
            ctor_name: "__EffYield".to_owned(),
            fields: vec![
                CoreExpr::Var(op_var.clone()),
                CoreExpr::Var(args_var.clone()),
                CoreExpr::Closure {
                    func: rehandle_fn,
                    captures: rcaps,
                },
            ],
        }
    } else {
        CoreExpr::IntLit(0)
    };

    for h in handlers.iter().rev() {
        let Some(&target_op_id) = info.op_ids.get(&h.op) else {
            continue;
        };
        let mut h_body = replace_resume_with_handle(
            h.body.clone(),
            &handle_fn,
            &cap_exprs,
            &k_var,
            !returns_bounce && matches!(h.body, CoreExpr::Resume(_)),
        );
        if returns_bounce {
            let mut bctx = BounceCtx {
                bounce_funcs: bounce_returning_funcs,
                handle_dispatch_funcs,
                op_ids: &info.op_ids,
                has_bounce_closures,
                top_fns,
            };
            h_body = bounce_transform_expr(h_body, &mut bctx, fresh, lifted);
        }

        let mut renamed_params = Vec::with_capacity(h.params.len());
        for p in &h.params {
            if cap_set.contains(p) {
                let pid = *fresh;
                *fresh += 1;
                let np = format!("{p}__bh_{pid}");
                h_body = rename_var_in_expr(h_body, p, &np);
                renamed_params.push(np);
            } else {
                renamed_params.push(p.clone());
            }
        }

        let unpacked_arm = match renamed_params.len() {
            0 => h_body,
            1 => CoreExpr::Let {
                name: renamed_params[0].clone(),
                value: Box::new(CoreExpr::Var(args_var.clone())),
                body: Box::new(h_body),
                purity: Purity::TotalPure,
            },
            _ => CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(args_var.clone())),
                alts: vec![CoreAlt {
                    tag: TAG_EFF_ARGS,
                    ctor_name: "__EffArgs".to_owned(),
                    bindings: renamed_params,
                    body: h_body,
                }],
                default: None,
            },
        };

        yield_branch = CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Eq,
                args: vec![
                    CoreExpr::Var(op_var.clone()),
                    CoreExpr::IntLit(target_op_id),
                ],
            }),
            then_br: Box::new(unpacked_arm),
            else_br: Box::new(yield_branch),
        };
    }

    let handle_body = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(bounce_var.clone())),
        alts: vec![
            CoreAlt {
                tag: TAG_EFF_DONE,
                ctor_name: "__EffDone".to_owned(),
                bindings: vec![done_var],
                body: done_branch,
            },
            CoreAlt {
                tag: TAG_EFF_YIELD,
                ctor_name: "__EffYield".to_owned(),
                bindings: vec![op_var, args_var, k_var],
                body: yield_branch,
            },
        ],
        default: None,
    };

    let mut params = caps;
    params.push(bounce_var);
    let mut param_types = vec![ValType::Unknown; params.len()];
    if let Some(last) = param_types.last_mut() {
        *last = ValType::HeapPtr;
    }
    lifted.push(CoreFunc {
        name: handle_fn.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: if returns_bounce {
            ValType::HeapPtr
        } else {
            ValType::Unknown
        },
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&handle_body),
        body: handle_body,
    });

    let mut call_args = cap_exprs;
    call_args.push(body_bounce);
    CoreExpr::App {
        func: handle_fn,
        args: call_args,
        is_tail: false,
    }
}

pub(super) fn replace_resume_with_handle(
    expr: CoreExpr,
    handle_fn: &str,
    captures: &[CoreExpr],
    k_var: &str,
    allow_tail: bool,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Resume(arg) => {
            let mut call_args = captures.to_vec();
            call_args.push(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(k_var.to_owned())),
                args: vec![*arg],
                is_tail: false,
            });
            CoreExpr::App {
                func: handle_fn.to_owned(),
                args: call_args,
                is_tail: allow_tail,
            }
        }
        other => other,
    })
}

pub(super) fn expr_calls_bounce_any(
    expr: &CoreExpr,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            bounce_funcs.contains(func)
                || args
                    .iter()
                    .any(|a| expr_calls_bounce_any(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Closure { func, captures } => {
            bounce_funcs.contains(func)
                || captures
                    .iter()
                    .any(|c| expr_calls_bounce_any(c, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_calls_bounce_any(closure, bounce_funcs, has_bounce_closures)
                || args
                    .iter()
                    .any(|a| expr_calls_bounce_any(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_calls_bounce_any(value, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| expr_calls_bounce_any(&b.value, bounce_funcs, has_bounce_closures))
                || expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_calls_bounce_any(e, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Throw(e) => expr_calls_bounce_any(e, bounce_funcs, has_bounce_closures),
        CoreExpr::While { cond, body } => {
            expr_calls_bounce_any(cond, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(handler, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| expr_calls_bounce_any(a, bounce_funcs, has_bounce_closures)),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_calls_bounce_any(cond, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(then_br, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(else_br, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_calls_bounce_any(scrutinee, bounce_funcs, has_bounce_closures)
                || alts
                    .iter()
                    .any(|a| expr_calls_bounce_any(&a.body, bounce_funcs, has_bounce_closures))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_calls_bounce_any(d, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
                || handlers
                    .iter()
                    .any(|h| expr_calls_bounce_any(&h.body, bounce_funcs, has_bounce_closures))
                || ret.as_ref().is_some_and(|(_, r)| {
                    expr_calls_bounce_any(r, bounce_funcs, has_bounce_closures)
                })
        }
        _ => false,
    }
}

pub(super) fn mark_uncaught_effect_calls(
    expr: CoreExpr,
    caught: &BTreeSet<String>,
    info: &EffectProgramInfo,
) -> CoreExpr {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught.clone();
            let new_handlers: Vec<CoreHandler> = handlers
                .into_iter()
                .map(|h| {
                    inner.insert(h.op.clone());
                    CoreHandler {
                        op: h.op,
                        params: h.params,
                        kind: h.kind,
                        body: mark_uncaught_effect_calls(h.body, caught, info),
                    }
                })
                .collect();
            let new_body = Box::new(mark_uncaught_effect_calls(*body, &inner, info));
            let new_ret =
                ret.map(|(v, b)| (v, Box::new(mark_uncaught_effect_calls(*b, caught, info))));
            CoreExpr::Handle {
                body: new_body,
                handlers: new_handlers,
                ret: new_ret,
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if info.is_bounce(&func)
                && let Some(missing) = info
                    .ops(&func)
                    .and_then(|ops| ops.iter().find(|op| !caught.contains(*op)))
            {
                return CoreExpr::Perform {
                    eff: None,
                    op: missing.clone(),
                    args: Vec::new(),
                };
            }
            CoreExpr::App {
                func,
                args: args
                    .into_iter()
                    .map(|a| mark_uncaught_effect_calls(a, caught, info))
                    .collect(),
                is_tail,
            }
        }
        other => map_expr_children(other, &mut |child| {
            mark_uncaught_effect_calls(child, caught, info)
        }),
    }
}
