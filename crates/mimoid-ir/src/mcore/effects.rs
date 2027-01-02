use super::*;

pub(super) const TAG_EFF_DONE: u32 = 0x4546_444E;
pub(super) const TAG_EFF_YIELD: u32 = 0x4546_594C;
pub const TAG_EFF_RAW_CTX: u32 = 0x4552_4358;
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
    effect_thunks: Option<EffectThunks>,
    fn_syms: SymTable,
    eff_ops: Vec<BTreeSet<String>>,
    tr_op_arities: BTreeMap<String, usize>,
    tail_resumptive_funcs: BitSet,
    bounce_funcs: BitSet,
    op_ids: BTreeMap<String, i64>,
    fn_bounce_closures: BitSet,
    /// Ops that a function performs without the ops of the closures it may call.
    definite_ops: Vec<BTreeSet<String>>,
    fn_closure_targets: Vec<BitSet>,
    /// The numbers of arguments of the closures that the functions of `fn_bounce_closures` may
    /// call.
    closure_arities: BTreeSet<usize>,
    evidence_slots: Vec<EvidenceSlot>,
    op_to_slot: BTreeMap<String, usize>,
    keyed_ops: BTreeSet<String>,
    keyed_layout: bool,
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
                | CoreExpr::Erased
                | CoreExpr::MakeEffectWitness { .. } => {}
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
    for f in &mut program.funcs {
        if !contains_handle(&f.body) {
            continue;
        }
        let mut seen: BTreeSet<SymId> = f.params.iter().map(|p| program.syms.intern(p)).collect();
        f.body = uniquify_binders(
            std::mem::replace(&mut f.body, CoreExpr::UnitLit),
            &mut seen,
            &mut program.syms,
            fresh,
        );
    }
    let effect_thunks = lower_effect_thunks(program, fresh);
    let info = EffectProgramInfo {
        effect_thunks,
        ..analyze_with_uniform_closures(program, fresh)
    };
    let max_args = max_closure_args(program);
    if !info.bounce_funcs.is_empty() {
        let syms = &mut program.syms;
        for func in &mut program.funcs {
            let in_bounce_fn = info.is_bounce(&func.name);
            let has_bounce_closures = info.has_bounce_closures(&func.name);
            let allowed = info.ops(&func.name).cloned().unwrap_or_default();
            func.body = mark_effect_calls(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                syms,
                &allowed,
                !in_bounce_fn,
                has_bounce_closures,
                &info,
            );
        }
    }
    let lazy = has_thunks(program);
    let mut lifted = Vec::new();
    let mut top_fns: BTreeSet<String> = program.funcs.iter().map(|f| f.name.clone()).collect();

    if !info.tail_resumptive_funcs.is_empty() {
        lower_tail_resumptive_cross_fn(program, &info, fresh, &mut lifted, &mut top_fns, stats);
        if !info.fn_bounce_closures.is_empty() {
            separate_evidence_calls(program, &info, &mut lifted, &mut top_fns);
        }
    }

    let mut needs_eff_runtime = !info.bounce_funcs.is_empty();
    let mut bounce_returning_funcs: BTreeSet<String> = info
        .bounce_funcs
        .iter()
        .map(|id| info.fn_syms.resolve(SymId(id as u32)).to_owned())
        .collect();
    bounce_returning_funcs.extend((0..=max_args).map(apply_name));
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

    let syms = &mut program.syms;
    for func in &mut program.funcs {
        let in_bounce_fn = info.is_bounce(&func.name);
        let fn_has_bounce_closures = info.has_bounce_closures(&func.name);
        let mut used_bounce = false;
        let outer_ops = BTreeSet::new();
        func.body = lower_handles_in_expr(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            syms,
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
        ensure_eff_runtime_helpers(
            &mut lifted,
            &mut program.syms,
            &mut program.ctors,
            info.keyed_layout,
            info.effect_thunks.is_some(),
        );
        for f in &lifted {
            top_fns.insert(f.name.clone());
        }
        let mut transformed_lifted = Vec::new();
        let syms = &mut program.syms;
        for func in &mut program.funcs {
            if info.is_bounce(&func.name) {
                func.ret_type = ValType::HeapPtr;
                let mut bctx = BounceCtx {
                    effect_thunks: info.effect_thunks.is_some(),
                    syms,
                    bounce_funcs: &mut bounce_returning_funcs,
                    handle_dispatch_funcs: &handle_dispatch_funcs,
                    op_ids: &info.op_ids,
                    has_bounce_closures: info.has_bounce_closures(&func.name),
                    closure_arities: &info.closure_arities,
                    top_fns: &mut top_fns,
                    keyed_layout: info.keyed_layout,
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
        add_apply_helpers(max_args, lazy, &mut lifted, &mut program.syms);
    }

    program.funcs.extend(lifted);
    program.rebuild_func_index();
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
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => true,
        CoreExpr::Prim { op, .. } => !matches!(op, PrimOp::ArrayGet | PrimOp::RefGet),
        _ => false,
    }
}

pub(super) fn collect_local_closure_flow(
    expr: &CoreExpr,
    var_clo: &mut BTreeMap<SymId, SymId>,
    non_callee_vars: &mut BTreeSet<SymId>,
    bare_escaping: &mut BTreeSet<SymId>,
    all_local: &mut BTreeSet<SymId>,
) {
    match expr {
        CoreExpr::Closure { func, captures } => {
            all_local.insert(*func);
            bare_escaping.insert(*func);
            for c in captures {
                collect_local_closure_flow(c, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Var(v) => {
            non_callee_vars.insert(*v);
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            match closure.as_ref() {
                CoreExpr::Var(_) => {}
                CoreExpr::Closure { func, captures } => {
                    all_local.insert(*func);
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
                all_local.insert(*func);
                var_clo.insert(*name, *func);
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
                    all_local.insert(*func);
                    var_clo.insert(b.name, *func);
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
    callee: SymId,
    args: &[CoreExpr],
    syms: &SymTable,
    fn_syms: &SymTable,
) -> Option<ClosureCallEdge> {
    let cid = fn_syms.get(syms.resolve(callee))?.as_usize();
    let mut direct_clos = Vec::new();
    let mut has_opaque_arg = false;
    for a in args {
        if let CoreExpr::Closure { func, .. } = a {
            if let Some(tid) = fn_syms.get(syms.resolve(*func)) {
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
    syms: &SymTable,
    fn_syms: &SymTable,
    edges: &mut Vec<ClosureCallEdge>,
) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            if let Some(edge) = build_closure_call_edge(*func, args, syms, fn_syms) {
                edges.push(edge);
            }
            for a in args {
                collect_call_edges_for_closures(a, syms, fn_syms, edges);
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(edge) = build_closure_call_edge(*func, captures, syms, fn_syms) {
                edges.push(edge);
            }
            for c in captures {
                collect_call_edges_for_closures(c, syms, fn_syms, edges);
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_call_edges_for_closures(value, syms, fn_syms, edges);
            collect_call_edges_for_closures(body, syms, fn_syms, edges);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_call_edges_for_closures(&b.value, syms, fn_syms, edges);
            }
            collect_call_edges_for_closures(body, syms, fn_syms, edges);
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => collect_call_edges_for_closures(e, syms, fn_syms, edges),
        CoreExpr::While { cond, body } => {
            collect_call_edges_for_closures(cond, syms, fn_syms, edges);
            collect_call_edges_for_closures(body, syms, fn_syms, edges);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_call_edges_for_closures(body, syms, fn_syms, edges);
            collect_call_edges_for_closures(handler, syms, fn_syms, edges);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_call_edges_for_closures(a, syms, fn_syms, edges);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_call_edges_for_closures(closure, syms, fn_syms, edges);
            for a in args {
                collect_call_edges_for_closures(a, syms, fn_syms, edges);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_call_edges_for_closures(cond, syms, fn_syms, edges);
            collect_call_edges_for_closures(then_br, syms, fn_syms, edges);
            collect_call_edges_for_closures(else_br, syms, fn_syms, edges);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_call_edges_for_closures(scrutinee, syms, fn_syms, edges);
            for a in alts {
                collect_call_edges_for_closures(&a.body, syms, fn_syms, edges);
            }
            if let Some(d) = default {
                collect_call_edges_for_closures(d, syms, fn_syms, edges);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_call_edges_for_closures(body, syms, fn_syms, edges);
            for h in handlers {
                collect_call_edges_for_closures(&h.body, syms, fn_syms, edges);
            }
            if let Some((_, r)) = ret {
                collect_call_edges_for_closures(r, syms, fn_syms, edges);
            }
        }
        _ => {}
    }
}

/// The closures among some values: those that are written there, and whether other values may be
/// closures too.
#[derive(Debug, Clone, Default)]
pub(super) struct ClosureArgs {
    direct: BTreeSet<usize>,
    opaque: bool,
}

impl ClosureArgs {
    fn add(&mut self, value: &CoreExpr, syms: &SymTable, fn_syms: &SymTable) {
        if let CoreExpr::Closure { func, .. } = value {
            self.direct
                .extend(fn_syms.get(syms.resolve(*func)).map(SymId::as_usize));
        } else if !is_scalar_non_closure_expr(value) {
            self.opaque = true;
        }
    }

    /// The closures, when the function that holds the values has the closures `flow`.
    pub(super) fn closures(&self, flow: &BitSet) -> BitSet {
        let mut out = if self.opaque {
            flow.clone()
        } else {
            BitSet::new()
        };
        for &t in &self.direct {
            out.insert(t);
        }
        out
    }
}

/// A way for a value to get from one function to another without a call of a named function.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ClosureChannel {
    /// From a `Perform` to the clauses of the operation.
    Argument(SymId),
    /// From a `Resume` to the `Perform`s of the operation.
    Answer(SymId),
    /// From a `Throw` to every `TryCatch`.
    Exception,
}

/// The values that leave and enter one function other than by a call of a named function.
#[derive(Debug, Clone, Default)]
pub(super) struct ClosureTransfers {
    /// The arguments of the calls of closures.
    pub(super) call_args: ClosureArgs,
    pub(super) sends: BTreeMap<ClosureChannel, ClosureArgs>,
    pub(super) receives: BTreeSet<ClosureChannel>,
}

impl ClosureTransfers {
    pub(super) fn of(body: &CoreExpr, syms: &SymTable, fn_syms: &SymTable) -> Self {
        let mut out = Self::default();
        out.walk(body.clone(), None, syms, fn_syms);
        out
    }

    /// `clause` is the operation of the enclosing clause, which a `Resume` answers.
    fn walk(&mut self, expr: CoreExpr, clause: Option<SymId>, syms: &SymTable, fn_syms: &SymTable) {
        match expr {
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                self.walk(*body, clause, syms, fn_syms);
                for h in handlers {
                    self.receives.insert(ClosureChannel::Argument(h.op));
                    self.walk(h.body, Some(h.op), syms, fn_syms);
                }
                if let Some((_, r)) = ret {
                    self.walk(*r, clause, syms, fn_syms);
                }
                return;
            }
            CoreExpr::CallClosure { ref args, .. } => {
                for a in args {
                    self.call_args.add(a, syms, fn_syms);
                }
            }
            CoreExpr::Perform { op, ref args, .. } => {
                self.receives.insert(ClosureChannel::Answer(op));
                let sent = self.sends.entry(ClosureChannel::Argument(op)).or_default();
                for a in args {
                    sent.add(a, syms, fn_syms);
                }
            }
            CoreExpr::Resume(ref value) => {
                if let Some(op) = clause {
                    self.sends
                        .entry(ClosureChannel::Answer(op))
                        .or_default()
                        .add(value, syms, fn_syms);
                }
            }
            CoreExpr::Throw(ref value) => {
                self.sends
                    .entry(ClosureChannel::Exception)
                    .or_default()
                    .add(value, syms, fn_syms);
            }
            CoreExpr::TryCatch { .. } => {
                self.receives.insert(ClosureChannel::Exception);
            }
            _ => {}
        }
        let _ = map_expr_children(expr, &mut |c| {
            self.walk(c, clause, syms, fn_syms);
            CoreExpr::UnitLit
        });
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
    let mut transfers = vec![ClosureTransfers::default(); n];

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
            if let Some(tid) = fn_syms.get(program.syms.resolve(*t)) {
                env_closures[fid].insert(tid.as_usize());
            }
        }
        for t in &escaping {
            if let Some(tid) = fn_syms.get(program.syms.resolve(*t)) {
                flow_closures[fid].insert(tid.as_usize());
                ret_closures[fid].insert(tid.as_usize());
            }
        }

        let mut edges = Vec::new();
        collect_call_edges_for_closures(&f.body, &program.syms, fn_syms, &mut edges);
        fn_calls[fid] = edges;
        transfers[fid] = ClosureTransfers::of(&f.body, &program.syms, fn_syms);
    }

    let mut channels: BTreeMap<ClosureChannel, BitSet> = BTreeMap::new();
    let mut receivers: BTreeMap<ClosureChannel, Vec<usize>> = BTreeMap::new();
    for (fid, t) in transfers.iter().enumerate() {
        for c in &t.receives {
            receivers.entry(c.clone()).or_default().push(fid);
        }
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

        for c in &transfers[fid].receives {
            if let Some(sent) = channels.get(c) {
                fid_env_or_flow_changed |= env_closures[fid].union_with(sent);
                fid_env_or_flow_changed |= flow_closures[fid].union_with(sent);
                if body_can_return_closure[fid] {
                    fid_ret_changed |= ret_closures[fid].union_with(sent);
                }
            }
        }
        for (c, args) in &transfers[fid].sends {
            let sent = args.closures(&flow_closures[fid]);
            if !sent.is_empty()
                && channels
                    .entry(c.clone())
                    .or_insert_with(|| BitSet::with_bits(n))
                    .union_with(&sent)
            {
                for &to in receivers.get(c).into_iter().flatten() {
                    enqueue(to, &mut queue, &mut in_queue);
                }
            }
        }
        // A closure that this function calls gets the closures among the arguments.
        let passed = transfers[fid].call_args.closures(&flow_closures[fid]);
        if !passed.is_empty() {
            tmp_set.copy_from(&env_closures[fid]);
            for tid in tmp_set.iter() {
                let mut changed = env_closures[tid].union_with(&passed);
                changed |= flow_closures[tid].union_with(&passed);
                if changed {
                    enqueue(tid, &mut queue, &mut in_queue);
                }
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
    for f in &program.funcs {
        intern_effect_ops_in_expr(&f.body, &program.syms, op_syms);
    }
}

fn intern_effect_ops_in_expr(expr: &CoreExpr, syms: &SymTable, op_syms: &mut SymTable) {
    let mut stack: Vec<&CoreExpr> = Vec::with_capacity(64);
    {
        stack.push(expr);
        while let Some(expr) = stack.pop() {
            match expr {
                CoreExpr::Perform { op, args, .. } => {
                    op_syms.intern(syms.resolve(*op));
                    stack.extend(args);
                }
                CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    stack.push(body);
                    for h in handlers {
                        op_syms.intern(syms.resolve(h.op));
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
                | CoreExpr::Erased
                | CoreExpr::MakeEffectWitness { .. } => {}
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

/// Finds the functions that wrap a clause's hidden continuation parameter as a closure.
fn captured_resume_wrappers(handler: &CoreHandler) -> Vec<SymId> {
    if handler.kind != HandlerKind::CaptureCont {
        return Vec::new();
    }
    let Some(&resume) = handler.params.last() else {
        return Vec::new();
    };
    let mut wrappers = Vec::new();
    walk_exprs(&handler.body, &mut |e| {
        if let CoreExpr::Closure { func, captures } = e
            && captures
                .iter()
                .any(|c| matches!(c, CoreExpr::Var(v) if *v == resume))
        {
            wrappers.push(*func);
        }
    });
    wrappers
}
/// The operations that leave the body of each function, and the closures it can call.
struct PerformedOps {
    fn_syms: SymTable,
    fn_closure_targets: Vec<BitSet>,
    sets: EffectSetTable,
    captured_ops: Vec<BitSet>,
}

fn performed_ops(program: &CoreProgram) -> PerformedOps {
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
    let mut captured_ops = vec![BitSet::with_bits(n_ops); n];
    let captured_handles: Vec<_> = program
        .funcs
        .iter()
        .enumerate()
        .flat_map(|(owner, f)| {
            let mut captured = Vec::new();
            walk_exprs(&f.body, &mut |e| {
                if let CoreExpr::Handle { handlers, .. } = e {
                    let wrappers: Vec<_> = handlers
                        .iter()
                        .flat_map(captured_resume_wrappers)
                        .filter_map(|sym| fn_syms.get(program.syms.resolve(sym)))
                        .collect();
                    if !wrappers.is_empty() {
                        captured.push((func_ids[owner], e, wrappers));
                    }
                }
            });
            captured
        })
        .collect();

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
                &program.syms,
                &sets.op_syms,
                FuncOps::Indexed(&fn_syms, &sets.can_perform),
                &closure_ops,
                &mut next_ops,
                &mut scratch,
            );
            next_ops.union_with(&captured_ops[fid]);
            if sets.can_perform[fid] != next_ops {
                sets.can_perform[fid].copy_from(&next_ops);
                changed = true;
            }
        }
        for (owner, handle, wrappers) in &captured_handles {
            fill_closure_ops_for_targets(
                &fn_closure_targets[*owner],
                &sets.can_perform,
                &mut closure_ops,
            );
            next_ops.clear();
            uncaught_ops_in_expr(
                handle,
                &program.syms,
                &sets.op_syms,
                FuncOps::Indexed(&fn_syms, &sets.can_perform),
                &closure_ops,
                &mut next_ops,
                &mut scratch,
            );
            for wrapper in wrappers {
                changed |= captured_ops[wrapper.as_usize()].union_with(&next_ops);
            }
            if let CoreExpr::Handle { handlers, .. } = handle {
                for h in handlers
                    .iter()
                    .filter(|h| h.kind == HandlerKind::CaptureCont)
                {
                    if let Some(op_id) = sets.op_syms.get(program.syms.resolve(h.op)) {
                        for wrapper in wrappers {
                            if !captured_ops[wrapper.as_usize()].contains(op_id.as_usize()) {
                                captured_ops[wrapper.as_usize()].insert(op_id.as_usize());
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    PerformedOps {
        fn_syms,
        fn_closure_targets,
        sets,
        captured_ops,
    }
}

/// The same operations by name, for the functions of `fn_syms`.
pub(super) struct Performed {
    pub(super) fn_syms: SymTable,
    pub(super) closure_targets: Vec<BitSet>,
    pub(super) ops: Vec<BTreeSet<String>>,
}

impl Performed {
    pub(super) fn of(program: &CoreProgram) -> Self {
        let performed = performed_ops(program);
        let sets = &performed.sets;
        let ops = sets.can_perform.iter().map(|s| sets.bitset_to_names(s));
        Self {
            ops: ops.collect(),
            closure_targets: performed.fn_closure_targets,
            fn_syms: performed.fn_syms,
        }
    }
}

pub(super) fn analyze_program_effects(
    program: &CoreProgram,
    forced_bounce: &BTreeSet<String>,
) -> EffectProgramInfo {
    let PerformedOps {
        fn_syms,
        fn_closure_targets,
        mut sets,
        captured_ops,
    } = performed_ops(program);
    let func_ids: Vec<usize> = program
        .funcs
        .iter()
        .map(|f| fn_syms.get(&f.name).expect("interned").as_usize())
        .collect();
    let n = fn_syms.len();
    let n_ops = sets.op_syms.len();
    let mut closure_ops = BitSet::with_bits(n_ops);
    let mut next_ops = BitSet::with_bits(n_ops);
    let mut scratch: Vec<BitSet> = Vec::new();

    let mut definite = vec![BitSet::with_bits(n_ops); n];
    let no_closure_ops = BitSet::with_bits(n_ops);
    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            next_ops.clear();
            uncaught_ops_in_expr(
                &f.body,
                &program.syms,
                &sets.op_syms,
                FuncOps::Indexed(&fn_syms, &definite),
                &no_closure_ops,
                &mut next_ops,
                &mut scratch,
            );
            if definite[fid] != next_ops {
                definite[fid].copy_from(&next_ops);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut keyed_ops = BTreeSet::new();
    let mut keyed_layout = false;
    for func in &program.funcs {
        walk_exprs(&func.body, &mut |expr| {
            if matches!(
                expr,
                CoreExpr::Perform {
                    effect_key: Some(_),
                    ..
                }
            ) {
                keyed_layout = true;
            }
            if let CoreExpr::Handle { handlers, .. } = expr {
                for handler in handlers {
                    if handler.effect_match.is_some() {
                        keyed_layout = true;
                        keyed_ops.insert(program.syms.resolve(handler.op).to_owned());
                    }
                }
            }
        });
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
            &program.syms,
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
                &program.syms,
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

    let is_general =
        |op: usize| (op_kind_masks[op] & OP_KIND_NON_TR_BIT) != 0 || op_arities[op].len() > 1;
    let mut bounce_funcs = BitSet::with_bits(n);
    for name in forced_bounce {
        if let Some(id) = fn_syms.get(name) {
            bounce_funcs.insert(id.as_usize());
        }
    }
    for (fid, effects) in captured_ops.iter().enumerate() {
        if !effects.is_empty() {
            bounce_funcs.insert(fid);
        }
    }
    for (fid, ops) in sets.eff_ops.iter().enumerate() {
        if ops.iter().any(&is_general) {
            bounce_funcs.insert(fid);
        }
    }
    // A closure outlives the handles around the place that makes it, so it must find its
    // handler when it runs. An evidence vector captured there would name the wrong one.
    for f in &program.funcs {
        let _ = rewrite_bottom_up(f.body.clone(), &mut |e| {
            if let CoreExpr::Closure { func, .. } = &e
                && let Some(id) = fn_syms.get(program.syms.resolve(*func))
                && !sets.eff_ops[id.as_usize()].is_empty()
            {
                bounce_funcs.insert(id.as_usize());
            }
            e
        });
    }
    // An evidence closure returns a plain value, and a bounce function takes no evidence
    // vector. So a call needs the bounce form when a clause that it can reach yields, or when a
    // bounce function leaves its operations to the caller.
    let calls = collect_effect_calls(program, &func_ids, &fn_syms, &fn_closure_targets, &sets);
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
                    &program.syms,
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
        for site in &calls.sites {
            let yields = |id: &usize| {
                let clause = &calls.clauses[*id];
                clause.ops.iter().any(&is_general)
                    || clause.calls.iter().any(|&c| bounce_funcs.contains(c))
            };
            if !bounce_funcs.contains(site.callee)
                && ((site.leaves && bounce_funcs.contains(site.caller))
                    || site.clauses.iter().any(yields))
            {
                bounce_funcs.insert(site.callee);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut fn_bounce_closures = BitSet::with_bits(n);
    for (fid, targets) in fn_closure_targets.iter().enumerate() {
        if !captured_ops[fid].is_empty() || targets.iter().any(|t| bounce_funcs.contains(t)) {
            fn_bounce_closures.insert(fid);
        }
    }
    let closure_arities =
        closure_arities(program, &fn_syms, &fn_closure_targets, &fn_bounce_closures);
    let mut tail_resumptive_funcs = BitSet::with_bits(n);
    for (fid, effects) in captured_ops.iter().enumerate() {
        if !effects.is_empty() {
            bounce_funcs.insert(fid);
        }
    }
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

    let definite_ops: Vec<BTreeSet<String>> =
        definite.iter().map(|bs| sets.bitset_to_names(bs)).collect();
    let eff_ops: Vec<BTreeSet<String>> = sets
        .eff_ops
        .iter()
        .map(|bs| sets.bitset_to_names(bs))
        .collect();

    EffectProgramInfo {
        effect_thunks: None,
        fn_syms,
        eff_ops,
        tr_op_arities,
        tail_resumptive_funcs,
        bounce_funcs,
        op_ids,
        fn_bounce_closures,
        definite_ops,
        closure_arities,
        fn_closure_targets,
        evidence_slots,
        op_to_slot,
        keyed_ops,
        keyed_layout,
    }
}

/// A handler clause: what its body leaves to the outside of its handle.
struct EffectClause {
    ops: BitSet,
    calls: Vec<usize>,
}

/// A call, or a closure, of a function that performs handled operations.
struct EffectCall {
    caller: usize,
    callee: usize,
    /// The clauses of the caller that the operations of the callee reach.
    clauses: Vec<usize>,
    /// Whether some operation gets out of the caller.
    leaves: bool,
}

#[derive(Default)]
struct EffectCalls {
    clauses: Vec<EffectClause>,
    sites: Vec<EffectCall>,
}

struct EffectCallWalker<'a> {
    syms: &'a SymTable,
    fn_syms: &'a SymTable,
    sets: &'a EffectSetTable,
    closure_targets: &'a BitSet,
    closure_ops: &'a BitSet,
    caller: usize,
    /// The enclosing handles, outermost first, as pairs of an operation and its clause.
    handles: Vec<Vec<(usize, usize)>>,
    /// The enclosing clauses, with the number of handles around each.
    inside: Vec<(usize, usize)>,
    out: EffectCalls,
}

impl EffectCallWalker<'_> {
    fn site(&mut self, callee: usize) {
        let mut ops = self.sets.eff_ops[callee].clone();
        if ops.is_empty() {
            return;
        }
        let mut clauses = Vec::new();
        for depth in (0..=self.handles.len()).rev() {
            if !ops.is_empty() {
                for &(at, clause) in &self.inside {
                    if at == depth {
                        self.out.clauses[clause].calls.push(callee);
                    }
                }
            }
            let Some(handle) = depth.checked_sub(1).map(|d| &self.handles[d]) else {
                break;
            };
            let hit: Vec<usize> = handle
                .iter()
                .filter(|(op, _)| ops.contains(*op))
                .map(|&(_, clause)| clause)
                .collect();
            for &(op, _) in handle {
                ops.remove(op);
            }
            for &clause in &hit {
                ops.union_with(&self.out.clauses[clause].ops);
            }
            clauses.extend(hit);
        }
        self.out.sites.push(EffectCall {
            caller: self.caller,
            callee,
            clauses,
            leaves: !ops.is_empty(),
        });
    }

    fn walk(&mut self, expr: CoreExpr) {
        match expr {
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                let mut handle = Vec::new();
                let mut scratch = Vec::new();
                for h in handlers {
                    let clause = self.out.clauses.len();
                    let mut ops = BitSet::with_bits(self.sets.op_syms.len());
                    uncaught_ops_in_expr(
                        &h.body,
                        self.syms,
                        &self.sets.op_syms,
                        FuncOps::Indexed(self.fn_syms, &self.sets.can_perform),
                        self.closure_ops,
                        &mut ops,
                        &mut scratch,
                    );
                    self.out.clauses.push(EffectClause {
                        ops,
                        calls: Vec::new(),
                    });
                    if let Some(op) = self.sets.op_syms.get(self.syms.resolve(h.op)) {
                        handle.push((op.as_usize(), clause));
                    }
                    self.inside.push((self.handles.len(), clause));
                    self.walk(h.body);
                    self.inside.pop();
                }
                if let Some((_, r)) = ret {
                    self.walk(*r);
                }
                self.handles.push(handle);
                self.walk(*body);
                self.handles.pop();
            }
            other => {
                match &other {
                    CoreExpr::App { func, .. } | CoreExpr::Closure { func, .. } => {
                        if let Some(id) = self.fn_syms.get(self.syms.resolve(*func)) {
                            self.site(id.as_usize());
                        }
                    }
                    CoreExpr::CallClosure { .. } => {
                        for t in self.closure_targets.iter() {
                            self.site(t);
                        }
                    }
                    _ => {}
                }
                let _ = map_expr_children(other, &mut |c| {
                    self.walk(c);
                    CoreExpr::UnitLit
                });
            }
        }
    }
}

fn collect_effect_calls(
    program: &CoreProgram,
    func_ids: &[usize],
    fn_syms: &SymTable,
    fn_closure_targets: &[BitSet],
    sets: &EffectSetTable,
) -> EffectCalls {
    let mut out = EffectCalls::default();
    let mut closure_ops = BitSet::with_bits(sets.op_syms.len());
    for (fi, f) in program.funcs.iter().enumerate() {
        let closure_targets = &fn_closure_targets[func_ids[fi]];
        fill_closure_ops_for_targets(closure_targets, &sets.can_perform, &mut closure_ops);
        let mut walker = EffectCallWalker {
            syms: &program.syms,
            fn_syms,
            sets,
            closure_targets,
            closure_ops: &closure_ops,
            caller: func_ids[fi],
            handles: Vec::new(),
            inside: Vec::new(),
            out,
        };
        walker.walk(f.body.clone());
        out = walker.out;
    }
    out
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
    syms: &SymTable,
    func_ops: &BTreeMap<String, BTreeSet<String>>,
    closure_ops: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut op_syms = SymTable::new();
    intern_effect_ops_in_expr(expr, syms, &mut op_syms);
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
        syms,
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
    syms: &SymTable,
    op_syms: &SymTable,
    func_ops: FuncOps<'_>,
    closure_ops: &BitSet,
    out: &mut BitSet,
    scratch: &mut Vec<BitSet>,
) {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            if let Some(id) = op_syms.get(syms.resolve(*op)) {
                out.insert(id.as_usize());
            }
            for a in args {
                uncaught_ops_in_expr(a, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::App { func, args, .. } => {
            if let Some(ops) = func_ops.get(syms.resolve(*func)) {
                out.union_with(ops);
            }
            for a in args {
                uncaught_ops_in_expr(a, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::Closure { captures, .. } => {
            for c in captures {
                uncaught_ops_in_expr(c, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            uncaught_ops_in_expr(closure, syms, op_syms, func_ops, closure_ops, out, scratch);
            for a in args {
                uncaught_ops_in_expr(a, syms, op_syms, func_ops, closure_ops, out, scratch);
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
                uncaught_ops_in_expr(
                    body,
                    syms,
                    op_syms,
                    func_ops,
                    closure_ops,
                    &mut body_ops,
                    scratch,
                );
                for h in handlers {
                    if !matches!(
                        h.effect_match,
                        Some(crate::frontend_ir::EffectKeyMatchExpr::Exact(_))
                    ) && let Some(id) = op_syms.get(syms.resolve(h.op))
                    {
                        body_ops.remove(id.as_usize());
                    }
                    uncaught_ops_in_expr(
                        &h.body,
                        syms,
                        op_syms,
                        func_ops,
                        closure_ops,
                        out,
                        scratch,
                    );
                }
                out.union_with(&body_ops);
                scratch.push(body_ops);
                if let Some((_, r)) = ret {
                    uncaught_ops_in_expr(r, syms, op_syms, func_ops, closure_ops, out, scratch);
                }
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            uncaught_ops_in_expr(value, syms, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(body, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                uncaught_ops_in_expr(&b.value, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
            uncaught_ops_in_expr(body, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            uncaught_ops_in_expr(e, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Throw(e) => {
            uncaught_ops_in_expr(e, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::While { cond, body } => {
            uncaught_ops_in_expr(cond, syms, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(body, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            uncaught_ops_in_expr(body, syms, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(handler, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                uncaught_ops_in_expr(a, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            uncaught_ops_in_expr(cond, syms, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(then_br, syms, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(else_br, syms, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            uncaught_ops_in_expr(
                scrutinee,
                syms,
                op_syms,
                func_ops,
                closure_ops,
                out,
                scratch,
            );
            for a in alts {
                uncaught_ops_in_expr(&a.body, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
            if let Some(d) = default {
                uncaught_ops_in_expr(d, syms, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_handle_reachability(
    expr: &CoreExpr,
    caught: &BitSet,
    syms: &SymTable,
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
                if let Some(op_id) = op_syms.get(syms.resolve(h.op)).map(|id| id.as_usize()) {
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
                    syms,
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
                syms,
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
                    syms,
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
            if let Some(fid) = fn_syms.get(syms.resolve(*func)) {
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
                    syms,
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
                syms,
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
                    syms,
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
                syms,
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
                syms,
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
                    syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                    syms,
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
                    syms,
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
                syms,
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
                    syms,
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
                    syms,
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
    syms: &SymTable,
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
                if let Some(op_id) = op_syms.get(syms.resolve(h.op)) {
                    inner_reach.remove(op_id.as_usize());
                }
                changed |= propagate_reachability_in_expr(
                    &h.body,
                    caller_reach,
                    syms,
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
                syms,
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
                    syms,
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
            if let Some(fid) = fn_syms.get(syms.resolve(*func)) {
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
                    syms,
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
                syms,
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
                    syms,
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
                syms,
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
                syms,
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
                    syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                syms,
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
                    syms,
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
                    syms,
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
                syms,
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
                    syms,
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
                    syms,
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
    syms: &SymTable,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    bounce_funcs: &BitSet,
    eff_ops: &[BitSet],
    has_bounce_closures: bool,
    caught_scratch: &mut Vec<BitSet>,
) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            (fn_syms.get(syms.resolve(*func)).is_some_and(|id| {
                let fid = id.as_usize();
                bounce_funcs.contains(fid)
                    && !eff_ops[fid].is_empty()
                    && !eff_ops[fid].is_subset(caught)
            })) || args.iter().any(|a| {
                expr_calls_bounce_uncaught(
                    a,
                    caught,
                    syms,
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
            (fn_syms.get(syms.resolve(*func)).is_some_and(|id| {
                let fid = id.as_usize();
                bounce_funcs.contains(fid)
                    && !eff_ops[fid].is_empty()
                    && !eff_ops[fid].is_subset(caught)
            })) || captures.iter().any(|c| {
                expr_calls_bounce_uncaught(
                    c,
                    caught,
                    syms,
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
                    syms,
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
                        syms,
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
                if let Some(op_id) = op_syms.get(syms.resolve(h.op)) {
                    inner.insert(op_id.as_usize());
                }
                if expr_calls_bounce_uncaught(
                    &h.body,
                    caught,
                    syms,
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
                    syms,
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
                syms,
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
                syms,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                body,
                caught,
                syms,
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
                    syms,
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
                syms,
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
                syms,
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
            syms,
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
                syms,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                body,
                caught,
                syms,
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
                syms,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                handler,
                caught,
                syms,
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
                syms,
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
                syms,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                then_br,
                caught,
                syms,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                else_br,
                caught,
                syms,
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
                syms,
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
                    syms,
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
                    syms,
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
    ev_vec: Option<SymId>,
    active_ops: BTreeMap<SymId, usize>,
}

pub(super) fn insert_internal_ctor(
    syms: &mut SymTable,
    ctors: &mut SymIdMap<CtorInfo>,
    name: &str,
    tag: u32,
    fields: &[&str],
    types: &[ValType],
) {
    debug_assert_eq!(fields.len(), types.len());
    let id = syms.intern(name);
    if !ctors.contains_key(id) {
        ctors.insert(
            id,
            CtorInfo {
                tag,
                arity: fields.len(),
                field_names: fields.iter().map(|s| (*s).to_owned()).collect(),
                field_types: types.to_vec(),
            },
        );
    }
}

pub(super) fn ensure_evidence_vec_ctor(
    syms: &mut SymTable,
    ctors: &mut SymIdMap<CtorInfo>,
    slot_count: usize,
) {
    if slot_count == 0 {
        return;
    }
    let field_names: Vec<String> = (0..slot_count).map(|i| format!("slot_{i}")).collect();
    let field_name_refs: Vec<&str> = field_names.iter().map(String::as_str).collect();
    let field_types = vec![ValType::Unknown; slot_count];
    insert_internal_ctor(
        syms,
        ctors,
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
    ensure_evidence_vec_ctor(
        &mut program.syms,
        &mut program.ctors,
        info.evidence_slots.len(),
    );

    let ev_vec_sym = program.syms.intern("__ev_vec");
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

    let syms = &mut program.syms;
    for func in &mut program.funcs {
        let mut active_ops = BTreeMap::new();
        let ev_vec = if info.is_tr(&func.name)
            && let Some(ops) = info.ops(&func.name)
        {
            for op in ops {
                let param_len = info.tr_op_arities.get(op).copied().unwrap_or(0);
                let op_sym = syms.intern(op);
                active_ops.insert(op_sym, param_len);
            }
            Some(ev_vec_sym)
        } else {
            None
        };
        let ev_env = EvidenceEnv { ev_vec, active_ops };
        func.body = rewrite_tr_evidence(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            syms,
            &ev_env,
            info,
            fresh,
            lifted,
            top_fns,
            stats,
        );
    }
}

#[derive(Clone)]
pub(super) struct KeyedEvidenceCandidate {
    matcher: crate::frontend_ir::EffectKeyMatchExpr<CoreExpr>,
    handler: CoreExpr,
    param_len: usize,
}

fn lift_keyed_dispatcher(
    syms: &mut SymTable,
    candidate: &KeyedEvidenceCandidate,
    parent: CoreExpr,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let name = format!("__ev_dispatch_keyed_{id}");
    let func = syms.intern(&name);
    let parent_name = format!("__ev_parent_{id}");
    let matcher_name = format!("__ev_matcher_{id}");
    let handler_name = format!("__ev_handler_{id}");
    let actual_name = format!("__ev_actual_{id}");
    let parent_var = syms.intern(&parent_name);
    let matcher_var = syms.intern(&matcher_name);
    let handler_var = syms.intern(&handler_name);
    let actual_var = syms.intern(&actual_name);
    let (match_value, wide) = match &candidate.matcher {
        crate::frontend_ir::EffectKeyMatchExpr::Exact(key) => (key_expr(syms, &[], key), false),
        crate::frontend_ir::EffectKeyMatchExpr::EffectWide(effect) => {
            (CoreExpr::StrLit(effect.clone()), true)
        }
    };
    let mut arg_names = Vec::new();
    let mut arg_exprs = Vec::new();
    for index in 0..candidate.param_len {
        let arg_name = format!("__ev_arg_{id}_{index}");
        arg_exprs.push(CoreExpr::Var(syms.intern(&arg_name)));
        arg_names.push(arg_name);
    }
    if arg_exprs.is_empty() {
        arg_exprs.push(CoreExpr::UnitLit);
        arg_names.push(format!("__ev_unit_{id}"));
    }
    let mut forward_args = vec![CoreExpr::Var(actual_var)];
    forward_args.extend(arg_exprs.iter().cloned());
    let miss = CoreExpr::If {
        cond: Box::new(CoreExpr::Prim {
            op: PrimOp::Eq,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::Var(parent_var), CoreExpr::IntLit(0)],
        }),
        then_br: Box::new(CoreExpr::BuiltinCall {
            name: syms.intern(crate::builtins::MATCH_FAIL_BUILTIN),
            args: vec![],
        }),
        else_br: Box::new(CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(parent_var)),
            args: forward_args,
            is_tail: false,
        }),
    };
    let body = CoreExpr::If {
        cond: Box::new(match_captured_effect_key(
            syms,
            actual_var,
            matcher_var,
            wide,
        )),
        then_br: Box::new(CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(handler_var)),
            args: arg_exprs,
            is_tail: false,
        }),
        else_br: Box::new(miss),
    };
    let mut params = vec![parent_name, matcher_name, handler_name, actual_name];
    params.extend(arg_names);
    top_fns.insert(name.clone());
    lifted.push(CoreFunc {
        name,
        is_pub: false,
        param_types: vec![ValType::Unknown; params.len()],
        params,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: vec![],
        assumes: vec![],
        inline_hint: InlineHint::None,
        purity: Purity::PartialPure,
        body,
    });
    CoreExpr::Closure {
        func,
        captures: vec![parent, match_value, candidate.handler.clone()],
    }
}

#[allow(clippy::too_many_arguments)]
fn build_evidence_slot(
    syms: &mut SymTable,
    idx: usize,
    outer: CoreExpr,
    overrides: &BTreeMap<usize, CoreExpr>,
    keyed_overrides: &BTreeMap<usize, Vec<KeyedEvidenceCandidate>>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let mut slot = overrides.get(&idx).cloned().unwrap_or(outer);
    if let Some(candidates) = keyed_overrides.get(&idx) {
        for candidate in candidates.iter().rev() {
            slot = lift_keyed_dispatcher(syms, candidate, slot, fresh, lifted, top_fns);
        }
    }
    slot
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_evidence_vector_binding(
    syms: &mut SymTable,
    outer_vec: Option<SymId>,
    ev_vec_var: SymId,
    overrides: &BTreeMap<usize, CoreExpr>,
    keyed_overrides: &BTreeMap<usize, Vec<KeyedEvidenceCandidate>>,
    slot_count: usize,
    body: CoreExpr,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let ev_ctor = syms.intern("__EvidenceVec");
    if let Some(outer_sym) = outer_vec {
        let outer_bindings: Vec<SymId> = (0..slot_count)
            .map(|_| {
                let id = *fresh;
                *fresh += 1;
                syms.intern_owned(format!("__ev_outer_{id}"))
            })
            .collect();
        let fields: Vec<CoreExpr> = (0..slot_count)
            .map(|idx| {
                build_evidence_slot(
                    syms,
                    idx,
                    CoreExpr::Var(outer_bindings[idx]),
                    overrides,
                    keyed_overrides,
                    fresh,
                    lifted,
                    top_fns,
                )
            })
            .collect();
        let let_vec = CoreExpr::Let {
            name: ev_vec_var,
            value: Box::new(CoreExpr::MakeCon {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: ev_ctor,
                fields,
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        };
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(outer_sym)),
            alts: vec![CoreAlt {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: ev_ctor,
                bindings: outer_bindings,
                body: let_vec,
            }],
            default: None,
        }
    } else {
        let fields: Vec<CoreExpr> = (0..slot_count)
            .map(|idx| {
                build_evidence_slot(
                    syms,
                    idx,
                    CoreExpr::IntLit(0),
                    overrides,
                    keyed_overrides,
                    fresh,
                    lifted,
                    top_fns,
                )
            })
            .collect();
        CoreExpr::Let {
            name: ev_vec_var,
            value: Box::new(CoreExpr::MakeCon {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: ev_ctor,
                fields,
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn rewrite_tr_evidence(
    expr: CoreExpr,
    syms: &mut SymTable,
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
                    effect_match: h.effect_match.clone(),
                    params: h.params,
                    kind: h.kind,
                    body: rewrite_tr_evidence(
                        h.body, syms, ev_env, info, fresh, lifted, top_fns, stats,
                    ),
                })
                .collect();
            let rewritten_ret = ret.map(|(v, b)| {
                (
                    v,
                    Box::new(rewrite_tr_evidence(
                        *b, syms, ev_env, info, fresh, lifted, top_fns, stats,
                    )),
                )
            });

            let calls_tr =
                expr_calls_any_in_bitset(&body, syms, &info.fn_syms, &info.tail_resumptive_funcs);
            if !calls_tr {
                let mut shadowed_env = ev_env.clone();
                for h in &rewritten_handlers {
                    shadowed_env.active_ops.remove(&h.op);
                }
                let rewritten_body = rewrite_tr_evidence(
                    *body,
                    syms,
                    &shadowed_env,
                    info,
                    fresh,
                    lifted,
                    top_fns,
                    stats,
                );
                return CoreExpr::Handle {
                    body: Box::new(rewritten_body),
                    handlers: rewritten_handlers,
                    ret: rewritten_ret,
                };
            }

            let mut overrides = BTreeMap::new();
            let mut keyed_overrides: BTreeMap<usize, Vec<KeyedEvidenceCandidate>> = BTreeMap::new();
            let mut inner_env = ev_env.clone();
            let ev_vec_id = *fresh;
            *fresh += 1;
            let ev_vec_var = syms.intern_owned(format!("__ev_vec_{ev_vec_id}"));
            inner_env.ev_vec = Some(ev_vec_var);

            for h in &rewritten_handlers {
                let slot = info
                    .op_to_slot
                    .get(syms.resolve(h.op))
                    .copied()
                    .filter(|&i| info.evidence_slots[i].is_tail_resumptive)
                    .filter(|_| {
                        !contains_any_perform(&h.body)
                            && !expr_applies_any_in_bitset(
                                &h.body,
                                syms,
                                &info.fn_syms,
                                &info.bounce_funcs,
                            )
                    });
                if let Some(slot_idx) = slot.filter(|_| is_single_shot_tr_handler(h)) {
                    let ev_clo = lift_tr_evidence_closure(h, syms, fresh, lifted, top_fns);
                    if info.keyed_ops.contains(syms.resolve(h.op)) {
                        if let Some(matcher) = &h.effect_match {
                            keyed_overrides.entry(slot_idx).or_default().push(
                                KeyedEvidenceCandidate {
                                    matcher: matcher.clone(),
                                    handler: ev_clo,
                                    param_len: h.params.len(),
                                },
                            );
                        }
                    } else {
                        overrides.insert(slot_idx, ev_clo);
                    }
                    inner_env.active_ops.insert(h.op, h.params.len());
                } else {
                    inner_env.active_ops.remove(&h.op);
                }
            }
            let rewritten_body =
                rewrite_tr_evidence(*body, syms, &inner_env, info, fresh, lifted, top_fns, stats);
            let mut wrapped_body = build_evidence_vector_binding(
                syms,
                ev_env.ev_vec,
                ev_vec_var,
                &overrides,
                &keyed_overrides,
                info.evidence_slots.len(),
                rewritten_body,
                fresh,
                lifted,
                top_fns,
            );

            let all_tr = rewritten_handlers.iter().all(is_single_shot_tr_handler);
            let calls_bounce =
                expr_calls_any_in_bitset(&wrapped_body, syms, &info.fn_syms, &info.bounce_funcs);
            if all_tr && !calls_bounce {
                stats.tail_resumptive_handlers += 1;
                wrapped_body =
                    inline_tail_resumptive(wrapped_body, syms, &rewritten_handlers, fresh);
                return wrap_ret(wrapped_body, rewritten_ret);
            }
            CoreExpr::Handle {
                body: Box::new(wrapped_body),
                handlers: rewritten_handlers,
                ret: rewritten_ret,
            }
        }
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => {
            let new_args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| rewrite_tr_evidence(a, syms, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            if let Some(&param_len) = ev_env.active_ops.get(&op)
                && let Some(ev_vec_var) = ev_env.ev_vec
                && let Some(&slot_idx) = info.op_to_slot.get(syms.resolve(op))
            {
                lower_tr_evidence_perform_slot(
                    syms,
                    eff,
                    op,
                    effect_key,
                    new_args,
                    ev_vec_var,
                    slot_idx,
                    param_len,
                    info.keyed_ops.contains(syms.resolve(op)),
                    fresh,
                )
            } else {
                CoreExpr::Perform {
                    eff,
                    op,
                    effect_key,
                    args: new_args,
                }
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } if info.is_tr(syms.resolve(func)) => {
            let new_args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| rewrite_tr_evidence(a, syms, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            let needed = info.ops(syms.resolve(func)).expect("tr func has ops");
            if let Some(missing) = needed.iter().find(|op| {
                !info.keyed_ops.contains(op.as_str())
                    && syms
                        .get(op)
                        .is_none_or(|id| !ev_env.active_ops.contains_key(&id))
            }) {
                let missing_sym = syms.intern(missing);
                return CoreExpr::Perform {
                    eff: None,
                    op: missing_sym,
                    effect_key: None,
                    args: Vec::new(),
                };
            }
            let ev_vec_var = ev_env.ev_vec.expect("active_ops non-empty implies ev_vec");
            let mut full_args = Vec::with_capacity(1 + new_args.len());
            full_args.push(CoreExpr::Var(ev_vec_var));
            full_args.extend(new_args);
            CoreExpr::App {
                func,
                args: full_args,
                is_tail,
            }
        }
        CoreExpr::Closure { func, captures } if info.is_tr(syms.resolve(func)) => {
            let new_caps: Vec<CoreExpr> = captures
                .into_iter()
                .map(|c| rewrite_tr_evidence(c, syms, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            let needed = info.ops(syms.resolve(func)).expect("tr func has ops");
            if let Some(missing) = needed.iter().find(|op| {
                !info.keyed_ops.contains(op.as_str())
                    && syms
                        .get(op)
                        .is_none_or(|id| !ev_env.active_ops.contains_key(&id))
            }) {
                let missing_sym = syms.intern(missing);
                return CoreExpr::Perform {
                    eff: None,
                    op: missing_sym,
                    effect_key: None,
                    args: Vec::new(),
                };
            }
            let ev_vec_var = ev_env.ev_vec.expect("active_ops non-empty implies ev_vec");
            let mut full_caps = Vec::with_capacity(1 + new_caps.len());
            full_caps.push(CoreExpr::Var(ev_vec_var));
            full_caps.extend(new_caps);
            CoreExpr::Closure {
                func,
                captures: full_caps,
            }
        }
        other => map_expr_children(other, &mut |child| {
            rewrite_tr_evidence(child, syms, ev_env, info, fresh, lifted, top_fns, stats)
        }),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_tr_evidence_perform_slot(
    syms: &mut SymTable,
    eff: Option<SymId>,
    op: SymId,
    effect_key: Option<crate::frontend_ir::EffectKeyExpr<CoreExpr>>,
    args: Vec<CoreExpr>,
    ev_vec_var: SymId,
    slot_idx: usize,
    param_len: usize,
    keyed: bool,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len {
        return CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        };
    }
    let mut bindings = Vec::with_capacity(slot_idx + 1);
    for _ in 0..slot_idx {
        let id = *fresh;
        *fresh += 1;
        bindings.push(syms.intern_owned(format!("__ev_unused_{id}")));
    }
    let clo_id = *fresh;
    *fresh += 1;
    let clo_var = syms.intern_owned(format!("__ev_clo_{clo_id}"));
    bindings.push(clo_var);

    let call = if keyed {
        lower_keyed_evidence_perform(syms, eff, op, effect_key, args, clo_var, param_len, fresh)
    } else {
        lower_tr_evidence_perform(
            syms,
            eff,
            op,
            effect_key,
            args,
            CoreExpr::Var(clo_var),
            param_len,
            fresh,
        )
    };
    let ev_ctor = syms.intern("__EvidenceVec");
    CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(ev_vec_var)),
        alts: vec![CoreAlt {
            tag: TAG_EVIDENCE_VEC,
            ctor_name: ev_ctor,
            bindings,
            body: call,
        }],
        default: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_keyed_evidence_perform(
    syms: &mut SymTable,
    eff: Option<SymId>,
    op: SymId,
    effect_key: Option<crate::frontend_ir::EffectKeyExpr<CoreExpr>>,
    args: Vec<CoreExpr>,
    dispatcher: SymId,
    param_len: usize,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len || effect_key.is_none() {
        return CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        };
    }
    let key = key_expr(syms, &[], effect_key.as_ref().expect("checked key"));
    let mut dispatch_args = vec![key];
    let mut extra = Vec::new();
    for (idx, arg) in args.into_iter().enumerate() {
        if idx < param_len {
            dispatch_args.push(arg);
        } else {
            extra.push(arg);
        }
    }
    if param_len == 0 {
        dispatch_args.push(CoreExpr::UnitLit);
    }
    let mut call = CoreExpr::CallClosure {
        closure: Box::new(CoreExpr::Var(dispatcher)),
        args: dispatch_args,
        is_tail: false,
    };
    for value in extra.into_iter().rev() {
        let id = *fresh;
        *fresh += 1;
        call = CoreExpr::Let {
            name: syms.intern_owned(format!("__ev_unused_{id}")),
            value: Box::new(value),
            body: Box::new(call),
            purity: Purity::TotalPure,
        };
    }
    call
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_tr_evidence_perform(
    syms: &mut SymTable,
    eff: Option<SymId>,
    op: SymId,
    effect_key: Option<crate::frontend_ir::EffectKeyExpr<CoreExpr>>,
    args: Vec<CoreExpr>,
    ev_clo: CoreExpr,
    param_len: usize,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len {
        return CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        };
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
                name: syms.intern_owned(format!("__tr_unused_{id}")),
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
            let v = syms.intern_owned(format!("__tr_arg_{id}"));
            head_vars.push(CoreExpr::Var(v));
            bindings.push((v, a));
        } else {
            bindings.push((syms.intern_owned(format!("__tr_unused_{id}")), a));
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
    syms: &mut SymTable,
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
    let captures: Vec<SymId> = fv
        .into_iter()
        .filter(|id| !top_fns.contains(syms.resolve(*id)))
        .collect();

    let id = *fresh;
    *fresh += 1;
    let fn_name = format!("__ev_h_{id}");
    let fn_sym = syms.intern(&fn_name);
    let mut params: Vec<String> = captures
        .iter()
        .map(|&id| syms.resolve(id).to_owned())
        .collect();
    if h.params.is_empty() {
        params.push(format!("__ev_unit_{id}"));
    } else {
        params.extend(h.params.iter().map(|&id| syms.resolve(id).to_owned()));
    }
    let param_types = vec![ValType::Unknown; params.len()];
    let body = (**val).clone();
    top_fns.insert(fn_name.clone());
    lifted.push(CoreFunc {
        name: fn_name,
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
        func: fn_sym,
        captures: captures.into_iter().map(CoreExpr::Var).collect(),
    }
}

/// Whether `root` calls one of `targets`, or makes a closure of one.
pub(super) fn expr_calls_any_in_bitset(
    root: &CoreExpr,
    syms: &SymTable,
    fn_syms: &SymTable,
    targets: &BitSet,
) -> bool {
    expr_uses_any_in_bitset(root, syms, fn_syms, targets, true)
}

/// Whether `root` calls one of `targets` by name. A clause that only makes a closure of a bounce
/// function gives a plain value: the closure.
fn expr_applies_any_in_bitset(
    root: &CoreExpr,
    syms: &SymTable,
    fn_syms: &SymTable,
    targets: &BitSet,
) -> bool {
    expr_uses_any_in_bitset(root, syms, fn_syms, targets, false)
}

fn expr_uses_any_in_bitset(
    root: &CoreExpr,
    syms: &SymTable,
    fn_syms: &SymTable,
    targets: &BitSet,
    closures: bool,
) -> bool {
    if targets.is_empty() {
        return false;
    }
    let mut stack: Vec<&CoreExpr> = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(syms.resolve(*func))
                    && targets.contains(id.as_usize())
                {
                    return true;
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if closures
                    && let Some(id) = fn_syms.get(syms.resolve(*func))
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
    syms: &mut SymTable,
    handlers: &[CoreHandler],
    ret: Option<(SymId, Box<CoreExpr>)>,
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
    let mut remaining = uncaught_ops_in_expr_names(&body, syms, func_ops, closure_ops);
    for op in handled_ops {
        if handlers.iter().any(|h| {
            syms.resolve(h.op) == op
                && !matches!(
                    h.effect_match,
                    Some(crate::frontend_ir::EffectKeyMatchExpr::Exact(_))
                )
        }) {
            remaining.remove(op);
        }
    }
    for h in handlers {
        remaining.extend(uncaught_ops_in_expr_names(
            &h.body,
            syms,
            func_ops,
            closure_ops,
        ));
    }
    if let Some((_, r)) = &ret {
        remaining.extend(uncaught_ops_in_expr_names(r, syms, func_ops, closure_ops));
    }
    // Outside a direct context, `mark_effect_calls` left the bounce calls of the clauses as
    // they are, so a handle whose clauses make one has to return a bounce too.
    let clauses_bounce = !outer_ops.is_empty()
        && clauses_call_bounce(
            handlers,
            &ret,
            syms,
            bounce_returning_funcs,
            fn_has_bounce_closures,
        );
    let capture_can_bounce = handlers
        .iter()
        .flat_map(captured_resume_wrappers)
        .any(|wrapper| info.is_bounce(syms.resolve(wrapper)));
    let emit_bounce =
        in_bounce_fn || clauses_bounce || capture_can_bounce || !remaining.is_disjoint(outer_ops);
    let lowered = lower_handle_on_bounce(
        body,
        syms,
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
    if emit_bounce && let CoreExpr::App { func, .. } = lowered {
        func_ops.insert(syms.resolve(func).to_owned(), remaining);
    }
    if emit_bounce && !in_bounce_fn && outer_ops.is_empty() {
        // The caller takes a value, and no operation leaves the handle.
        return CoreExpr::App {
            func: syms.intern("__eff_unwrap"),
            args: vec![lowered],
            is_tail: false,
        };
    }
    lowered
}

/// Returns `true` when a clause or the return clause of a handle makes a bounce call.
fn clauses_call_bounce(
    handlers: &[CoreHandler],
    ret: &Option<(SymId, Box<CoreExpr>)>,
    syms: &SymTable,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    handlers
        .iter()
        .map(|h| &h.body)
        .chain(ret.iter().map(|(_, r)| r.as_ref()))
        .any(|e| expr_calls_bounce_any(e, syms, bounce_funcs, has_bounce_closures))
}

/// Returns `true` when the body, a clause, or the return clause of a handle performs an
/// operation that an enclosing handle, or the caller of a bounce function, receives.
fn effects_leave_handle(
    body: &CoreExpr,
    handlers: &[CoreHandler],
    ret: &Option<(SymId, Box<CoreExpr>)>,
    syms: &SymTable,
    handled_ops: &BTreeSet<String>,
    outer_ops: &BTreeSet<String>,
    in_bounce_fn: bool,
) -> bool {
    let no_funcs = BTreeMap::new();
    let no_closures = BTreeSet::new();
    let mut left = uncaught_ops_in_expr_names(body, syms, &no_funcs, &no_closures);
    left.retain(|op| {
        !handled_ops.contains(op)
            || handlers.iter().all(|h| {
                syms.resolve(h.op) != op
                    || matches!(
                        h.effect_match,
                        Some(crate::frontend_ir::EffectKeyMatchExpr::Exact(_))
                    )
            })
    });
    for h in handlers {
        left.extend(uncaught_ops_in_expr_names(
            &h.body,
            syms,
            &no_funcs,
            &no_closures,
        ));
    }
    if let Some((_, r)) = ret {
        left.extend(uncaught_ops_in_expr_names(r, syms, &no_funcs, &no_closures));
    }
    !left.is_disjoint(outer_ops) || (in_bounce_fn && !left.is_empty())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_handles_in_expr(
    expr: CoreExpr,
    syms: &mut SymTable,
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
                next_outer.insert(syms.resolve(h.op).to_owned());
            }
            let body = Box::new(lower_handles_in_expr(
                *body,
                syms,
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
                    effect_match: h.effect_match.clone(),
                    params: h.params,
                    kind: h.kind,
                    body: lower_handles_in_expr(
                        h.body,
                        syms,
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
                        syms,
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

            let handled_ops: BTreeSet<String> = handlers
                .iter()
                .map(|h| syms.resolve(h.op).to_owned())
                .collect();
            let needs_bounce = handlers.iter().any(|h| h.kind == HandlerKind::CaptureCont)
                || expr_calls_bounce_any(
                    &body,
                    syms,
                    bounce_returning_funcs,
                    fn_has_bounce_closures,
                )
                || (in_bounce_fn && contains_uncaught_perform(&body, syms, &handled_ops))
                || (handlers.iter().any(|h| h.effect_match.is_some())
                    && contains_dynamic_effect_key(&body))
                || handlers
                    .iter()
                    .any(|h| h.effect_match.is_some() && !is_single_shot_tr_handler(h));
            if needs_bounce {
                *used_bounce = true;
                stats.general_cont_handlers += 1;
                return emit_bounce_handle_for_outer(
                    *body,
                    syms,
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
                let res = inline_tail_resumptive(*body, syms, &handlers, fresh);
                wrap_ret(res, ret)
            } else {
                stats.general_cont_handlers += 1;
                // A clause runs outside its own handle, so a clause that performs an operation
                // of the same handle, or makes a bounce call, must not be inlined into the body.
                let tr_only: Vec<CoreHandler> = handlers
                    .iter()
                    .filter(|h| {
                        is_single_shot_tr_handler(h)
                            && !contains_handled_perform(&h.body, syms, &handled_ops)
                            && !expr_calls_bounce_any(
                                &h.body,
                                syms,
                                bounce_returning_funcs,
                                fn_has_bounce_closures,
                            )
                    })
                    .cloned()
                    .collect();
                let pre_inlined = if tr_only.is_empty() {
                    *body
                } else {
                    inline_tail_resumptive(*body, syms, &tr_only, fresh)
                };
                // The split below moves the rest of the body, later clauses, and the return
                // clause into `_kcont_*` functions, out of reach of the enclosing handles.
                let reaches_outer = effects_leave_handle(
                    &pre_inlined,
                    &handlers,
                    &ret,
                    syms,
                    &handled_ops,
                    outer_ops,
                    in_bounce_fn,
                );
                let clauses_bounce = (in_bounce_fn || !outer_ops.is_empty())
                    && clauses_call_bounce(
                        &handlers,
                        &ret,
                        syms,
                        bounce_returning_funcs,
                        fn_has_bounce_closures,
                    );
                if reaches_outer
                    || clauses_bounce
                    || has_nonlinear_handled_perform(&pre_inlined, syms, &handled_ops)
                {
                    *used_bounce = true;
                    return emit_bounce_handle_for_outer(
                        pre_inlined,
                        syms,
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
                lower_general_handle(pre_inlined, syms, &handlers, ret, fresh, lifted, top_fns)
            }
        }
        other => map_expr_children(other, &mut |child| {
            lower_handles_in_expr(
                child,
                syms,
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

pub(super) fn contains_handled_perform(
    expr: &CoreExpr,
    syms: &SymTable,
    handled_ops: &BTreeSet<String>,
) -> bool {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            handled_ops.contains(syms.resolve(*op))
                || args
                    .iter()
                    .any(|a| contains_handled_perform(a, syms, handled_ops))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            contains_handled_perform(value, syms, handled_ops)
                || contains_handled_perform(body, syms, handled_ops)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_handled_perform(&b.value, syms, handled_ops))
                || contains_handled_perform(body, syms, handled_ops)
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => contains_handled_perform(e, syms, handled_ops),
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| contains_handled_perform(a, syms, handled_ops)),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_handled_perform(closure, syms, handled_ops)
                || args
                    .iter()
                    .any(|a| contains_handled_perform(a, syms, handled_ops))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_handled_perform(cond, syms, handled_ops)
                || contains_handled_perform(then_br, syms, handled_ops)
                || contains_handled_perform(else_br, syms, handled_ops)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_handled_perform(scrutinee, syms, handled_ops)
                || alts
                    .iter()
                    .any(|a| contains_handled_perform(&a.body, syms, handled_ops))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_handled_perform(d, syms, handled_ops))
        }
        CoreExpr::While { cond, body } => {
            contains_handled_perform(cond, syms, handled_ops)
                || contains_handled_perform(body, syms, handled_ops)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_handled_perform(body, syms, handled_ops)
                || contains_handled_perform(handler, syms, handled_ops)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut rem = handled_ops.clone();
            for h in handlers {
                rem.remove(syms.resolve(h.op));
            }
            (!rem.is_empty() && contains_handled_perform(body, syms, &rem))
                || handlers
                    .iter()
                    .any(|h| contains_handled_perform(&h.body, syms, handled_ops))
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_handled_perform(r, syms, handled_ops))
        }
        _ => false,
    }
}

pub(super) fn has_nonlinear_handled_perform(
    expr: &CoreExpr,
    syms: &SymTable,
    handled_ops: &BTreeSet<String>,
) -> bool {
    match expr {
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_handled_perform(body, syms, handled_ops)
                || contains_handled_perform(handler, syms, handled_ops)
        }
        CoreExpr::While { cond, body } => {
            contains_handled_perform(cond, syms, handled_ops)
                || contains_handled_perform(body, syms, handled_ops)
        }
        CoreExpr::Throw(e) => contains_handled_perform(e, syms, handled_ops),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_handled_perform(&b.value, syms, handled_ops))
                || has_nonlinear_handled_perform(body, syms, handled_ops)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_handled_perform(body, syms, handled_ops)
                || contains_handled_perform(cont, syms, handled_ops)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_nonlinear_handled_perform(cond, syms, handled_ops)
                || contains_handled_perform(then_br, syms, handled_ops)
                || contains_handled_perform(else_br, syms, handled_ops)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_nonlinear_handled_perform(scrutinee, syms, handled_ops)
                || alts
                    .iter()
                    .any(|a| contains_handled_perform(&a.body, syms, handled_ops))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_handled_perform(d, syms, handled_ops))
        }
        CoreExpr::Let { value, body, .. } => {
            has_nonlinear_handled_perform(value, syms, handled_ops)
                || has_nonlinear_handled_perform(body, syms, handled_ops)
                || (!is_trivial_pure_for_let(value)
                    && contains_handled_perform(body, syms, handled_ops))
        }
        CoreExpr::LetThunk { value, body, .. } => {
            contains_handled_perform(value, syms, handled_ops)
                || has_nonlinear_handled_perform(body, syms, handled_ops)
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
            .any(|a| has_nonlinear_handled_perform(a, syms, handled_ops)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_nonlinear_handled_perform(closure, syms, handled_ops)
                || args
                    .iter()
                    .any(|a| has_nonlinear_handled_perform(a, syms, handled_ops))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            has_nonlinear_handled_perform(e, syms, handled_ops)
        }
        _ => false,
    }
}

pub(super) fn wrap_ret(expr: CoreExpr, ret: Option<(SymId, Box<CoreExpr>)>) -> CoreExpr {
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
    syms: &mut SymTable,
    handlers: &[CoreHandler],
    fresh: &mut usize,
) -> CoreExpr {
    // A nested handle receives its own operations first.
    if let CoreExpr::Handle {
        body,
        handlers: nested,
        ret,
    } = expr
    {
        let left: Vec<CoreHandler> = handlers
            .iter()
            .filter(|h| {
                nested
                    .iter()
                    .all(|n| n.op != h.op || n.effect_match.is_some())
            })
            .cloned()
            .collect();
        return CoreExpr::Handle {
            body: Box::new(inline_tail_resumptive(*body, syms, &left, fresh)),
            handlers: nested
                .into_iter()
                .map(|n| CoreHandler {
                    op: n.op,
                    effect_match: n.effect_match.clone(),
                    params: n.params,
                    kind: n.kind,
                    body: inline_tail_resumptive(n.body, syms, handlers, fresh),
                })
                .collect(),
            ret: ret.map(|(v, r)| {
                (
                    v,
                    Box::new(inline_tail_resumptive(*r, syms, handlers, fresh)),
                )
            }),
        };
    }
    let expr = map_expr_children(expr, &mut |c| {
        inline_tail_resumptive(c, syms, handlers, fresh)
    });
    match expr {
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => {
            let mut fallback = CoreExpr::Perform {
                eff,
                op,
                effect_key: effect_key.clone(),
                args: args.clone(),
            };
            for h in handlers.iter().rev().filter(|h| h.op == op) {
                let CoreExpr::Resume(val) = &h.body else {
                    continue;
                };
                if h.params.len() > args.len() {
                    continue;
                }
                let condition = match (&effect_key, &h.effect_match) {
                    (None, None) => CoreExpr::BoolLit(true),
                    (Some(key), Some(matcher)) => match_key_expr(syms, &[], key, matcher),
                    _ => continue,
                };
                if matches!(condition, CoreExpr::BoolLit(false)) {
                    continue;
                }
                let mut out = (**val).clone();
                let mut avoid = BTreeSet::new();
                for a in &args {
                    collect_free_vars(a, &mut avoid);
                }
                let mut renamed_params = Vec::with_capacity(h.params.len());
                for &p in &h.params {
                    if avoid.contains(&p) {
                        let id = *fresh;
                        *fresh += 1;
                        let np = syms.intern_owned(format!("{}__tr_{id}", syms.resolve(p)));
                        out = rename_var_in_expr(out, syms, p, np);
                        renamed_params.push(np);
                    } else {
                        renamed_params.push(p);
                    }
                }
                let mut bindings = Vec::with_capacity(args.len());
                for (idx, a) in args.iter().cloned().enumerate() {
                    if let Some(&p) = renamed_params.get(idx) {
                        bindings.push((p, a));
                    } else {
                        let id = *fresh;
                        *fresh += 1;
                        bindings.push((syms.intern_owned(format!("__tr_unused_{id}")), a));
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
                fallback = if matches!(condition, CoreExpr::BoolLit(true)) {
                    out
                } else {
                    CoreExpr::If {
                        cond: Box::new(condition),
                        then_br: Box::new(out),
                        else_br: Box::new(fallback),
                    }
                };
            }
            fallback
        }
        other => other,
    }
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

pub(super) fn contains_uncaught_perform(
    expr: &CoreExpr,
    syms: &SymTable,
    caught: &BTreeSet<String>,
) -> bool {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            !caught.contains(syms.resolve(*op))
                || args
                    .iter()
                    .any(|a| contains_uncaught_perform(a, syms, caught))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught.clone();
            for h in handlers {
                inner.insert(syms.resolve(h.op).to_owned());
                if contains_uncaught_perform(&h.body, syms, caught) {
                    return true;
                }
            }
            contains_uncaught_perform(body, syms, &inner)
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_uncaught_perform(r, syms, caught))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            contains_uncaught_perform(value, syms, caught)
                || contains_uncaught_perform(body, syms, caught)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_uncaught_perform(&b.value, syms, caught))
                || contains_uncaught_perform(body, syms, caught)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_uncaught_perform(e, syms, caught)
        }
        CoreExpr::Throw(e) => contains_uncaught_perform(e, syms, caught),
        CoreExpr::While { cond, body } => {
            contains_uncaught_perform(cond, syms, caught)
                || contains_uncaught_perform(body, syms, caught)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_uncaught_perform(body, syms, caught)
                || contains_uncaught_perform(handler, syms, caught)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| contains_uncaught_perform(a, syms, caught)),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_uncaught_perform(closure, syms, caught)
                || args
                    .iter()
                    .any(|a| contains_uncaught_perform(a, syms, caught))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_uncaught_perform(cond, syms, caught)
                || contains_uncaught_perform(then_br, syms, caught)
                || contains_uncaught_perform(else_br, syms, caught)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_uncaught_perform(scrutinee, syms, caught)
                || alts
                    .iter()
                    .any(|a| contains_uncaught_perform(&a.body, syms, caught))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_uncaught_perform(d, syms, caught))
        }
        _ => false,
    }
}

pub(super) fn rename_var_in_expr(
    expr: CoreExpr,
    syms: &SymTable,
    old: SymId,
    new: SymId,
) -> CoreExpr {
    if old == new {
        return expr;
    }
    match expr {
        CoreExpr::Var(v) => {
            if v == old {
                CoreExpr::Var(new)
            } else {
                CoreExpr::Var(v)
            }
        }
        CoreExpr::Assume { pred, body } => {
            let old_s = syms.resolve(old);
            let new_s = syms.resolve(new);
            let new_pred = match pred {
                ConstraintPred::GtZero(v) => {
                    ConstraintPred::GtZero(if v == old_s { new_s.to_owned() } else { v })
                }
                ConstraintPred::GeZero(v) => {
                    ConstraintPred::GeZero(if v == old_s { new_s.to_owned() } else { v })
                }
                ConstraintPred::NeZero(v) => {
                    ConstraintPred::NeZero(if v == old_s { new_s.to_owned() } else { v })
                }
            };
            CoreExpr::Assume {
                pred: new_pred,
                body: Box::new(rename_var_in_expr(*body, syms, old, new)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = rename_var_in_expr(*value, syms, old, new);
            let new_body = if name == old {
                *body
            } else {
                rename_var_in_expr(*body, syms, old, new)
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
                    value: Box::new(rename_var_in_expr(*value, syms, old, new)),
                    body: Box::new(rename_var_in_expr(*body, syms, old, new)),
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
                            value: rename_var_in_expr(b.value, syms, old, new),
                        })
                        .collect(),
                    body: Box::new(rename_var_in_expr(*body, syms, old, new)),
                }
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let new_body = if params.contains(&old) {
                *body
            } else {
                rename_var_in_expr(*body, syms, old, new)
            };
            CoreExpr::Join {
                name,
                params,
                body: Box::new(new_body),
                cont: Box::new(rename_var_in_expr(*cont, syms, old, new)),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_s = rename_var_in_expr(*scrutinee, syms, old, new);
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let nb = if a.bindings.contains(&old) {
                        a.body
                    } else {
                        rename_var_in_expr(a.body, syms, old, new)
                    };
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: nb,
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(rename_var_in_expr(*d, syms, old, new)));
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
            body: Box::new(rename_var_in_expr(*body, syms, old, new)),
            handlers: handlers
                .into_iter()
                .map(|h| {
                    let nb = if h.params.contains(&old) {
                        h.body
                    } else {
                        rename_var_in_expr(h.body, syms, old, new)
                    };
                    CoreHandler {
                        op: h.op,
                        effect_match: h.effect_match.clone(),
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
                    rename_var_in_expr(*b, syms, old, new)
                };
                (v, Box::new(nb))
            }),
        },
        CoreExpr::While { cond, body } => CoreExpr::While {
            cond: Box::new(rename_var_in_expr(*cond, syms, old, new)),
            body: Box::new(rename_var_in_expr(*body, syms, old, new)),
        },
        CoreExpr::Throw(e) => CoreExpr::Throw(Box::new(rename_var_in_expr(*e, syms, old, new))),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = rename_var_in_expr(*body, syms, old, new);
            let new_handler = if catch_var == old {
                *handler
            } else {
                rename_var_in_expr(*handler, syms, old, new)
            };
            CoreExpr::TryCatch {
                body: Box::new(new_body),
                catch_var,
                handler: Box::new(new_handler),
            }
        }
        other => map_expr_children(other, &mut |c| rename_var_in_expr(c, syms, old, new)),
    }
}

pub(super) fn collect_handlers_and_ret_free_vars(
    handlers: &[CoreHandler],
    ret: &Option<(SymId, Box<CoreExpr>)>,
) -> BTreeSet<SymId> {
    let mut out = BTreeSet::new();
    for h in handlers {
        let mut hfv = BTreeSet::new();
        collect_free_vars(&h.body, &mut hfv);
        if let Some(matcher) = &h.effect_match {
            collect_match_free_vars(matcher, &mut hfv);
        }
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
    params: &[SymId],
    args: Vec<CoreExpr>,
    mut body: CoreExpr,
    syms: &mut SymTable,
    avoid_vars: &BTreeSet<SymId>,
    fresh: &mut usize,
) -> CoreExpr {
    let mut renamed_params = Vec::with_capacity(params.len());
    for &p in params {
        if avoid_vars.contains(&p) {
            let id = *fresh;
            *fresh += 1;
            let np = syms.intern_owned(format!("{}__hp_{id}", syms.resolve(p)));
            body = rename_var_in_expr(body, syms, p, np);
            renamed_params.push(np);
        } else {
            renamed_params.push(p);
        }
    }
    let mut pairs: Vec<(SymId, CoreExpr)> = Vec::with_capacity(args.len());
    for (idx, a) in args.into_iter().enumerate() {
        if let Some(&p) = renamed_params.get(idx) {
            pairs.push((p, a));
        } else {
            let id = *fresh;
            *fresh += 1;
            pairs.push((syms.intern_owned(format!("_hunused_{id}")), a));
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
    ret: Option<(SymId, Box<CoreExpr>)>,
    syms: &mut SymTable,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> (Vec<CoreHandler>, Option<(SymId, Box<CoreExpr>)>) {
    let lifted_ret = match ret {
        Some((rvar, rbody))
            if !matches!(&*rbody, CoreExpr::Var(v) if *v == rvar)
                && expr_node_count(&rbody) > 2 =>
        {
            let id = *fresh;
            *fresh += 1;
            let mut fv = BTreeSet::new();
            collect_free_vars(&rbody, &mut fv);
            fv.remove(&rvar);
            let caps: Vec<SymId> = fv
                .into_iter()
                .filter(|id| !top_fns.contains(syms.resolve(*id)))
                .collect();
            let ret_fn = format!("_kret_{id}");
            let ret_fn_sym = syms.intern(&ret_fn);
            let mut params: Vec<String> =
                caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
            params.push(syms.resolve(rvar).to_owned());
            let param_types = vec![ValType::Unknown; params.len()];
            top_fns.insert(ret_fn.clone());
            lifted.push(CoreFunc {
                name: ret_fn,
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
            let arg_var = syms.intern_owned(format!("_krv_{id}"));
            let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
            call_args.push(CoreExpr::Var(arg_var));
            Some((
                arg_var,
                Box::new(CoreExpr::App {
                    func: ret_fn_sym,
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
            let caps: Vec<SymId> = fv
                .into_iter()
                .filter(|id| !top_fns.contains(syms.resolve(*id)))
                .collect();
            let h_fn = format!("_habort_{id}");
            let h_fn_sym = syms.intern(&h_fn);
            let mut params: Vec<String> =
                caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
            params.extend(h.params.iter().map(|&id| syms.resolve(id).to_owned()));
            let param_types = vec![ValType::Unknown; params.len()];
            top_fns.insert(h_fn.clone());
            lifted.push(CoreFunc {
                name: h_fn,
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
            call_args.extend(h.params.iter().copied().map(CoreExpr::Var));
            out_handlers.push(CoreHandler {
                op: h.op,
                effect_match: h.effect_match.clone(),
                params: h.params.clone(),
                kind: h.kind,
                body: CoreExpr::App {
                    func: h_fn_sym,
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

#[allow(clippy::too_many_arguments)]
pub(super) fn push_let_into_branch_expr(
    name: SymId,
    value: CoreExpr,
    inner: CoreExpr,
    purity: Purity,
    syms: &mut SymTable,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let cont_fn_call = if matches!(&inner, CoreExpr::Var(v) if *v == name) {
        None
    } else {
        let id = *fresh;
        *fresh += 1;
        let mut fv = BTreeSet::new();
        collect_free_vars(&inner, &mut fv);
        fv.remove(&name);
        let caps: Vec<SymId> = fv
            .into_iter()
            .filter(|id| !top_fns.contains(syms.resolve(*id)))
            .collect();
        let fn_name = format!("_klet_{id}");
        let fn_sym = syms.intern(&fn_name);
        let mut params: Vec<String> = caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
        params.push(syms.resolve(name).to_owned());
        let param_types = vec![ValType::Unknown; params.len()];
        top_fns.insert(fn_name.clone());
        lifted.push(CoreFunc {
            name: fn_name,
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
        call_args.push(CoreExpr::Var(name));
        Some(CoreExpr::App {
            func: fn_sym,
            args: call_args,
            is_tail: false,
        })
    };

    let wrap_arm = |arm: CoreExpr| -> CoreExpr {
        match &cont_fn_call {
            None => arm,
            Some(call_expr) => CoreExpr::Let {
                name,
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
                    fv.remove(&name);
                    fv
                }
                None => BTreeSet::new(),
            };
            let new_alts = alts
                .into_iter()
                .map(|mut a| {
                    for b in &mut a.bindings {
                        if avoid.contains(b) {
                            let id = *fresh;
                            *fresh += 1;
                            let nb = syms.intern_owned(format!("{}__hl_{id}", syms.resolve(*b)));
                            a.body = rename_var_in_expr(a.body, syms, *b, nb);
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
            name,
            value: Box::new(other),
            body: Box::new(cont_fn_call.unwrap_or(CoreExpr::Var(name))),
            purity,
        },
    }
}

pub(super) fn lower_general_handle(
    mut body: CoreExpr,
    syms: &mut SymTable,
    handlers: &[CoreHandler],
    ret: Option<(SymId, Box<CoreExpr>)>,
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

    if contains_nested_join(&body) {
        let mut scope = BTreeSet::new();
        collect_free_vars(&body, &mut scope);
        let mut joins_lifted = Vec::new();
        body = lift_joins_for_cps(body, syms, &mut scope, fresh, &mut joins_lifted, true);
        for jf in &joins_lifted {
            top_fns.insert(jf.name.clone());
        }
        lifted.extend(joins_lifted);
    }

    if !contains_any_perform(&body) {
        return wrap_ret(body, ret);
    }

    let probe = syms.intern("_probe");
    match body {
        CoreExpr::Assume { pred, body: inner } => CoreExpr::Assume {
            pred,
            body: Box::new(lower_general_handle(
                *inner, syms, handlers, ret, fresh, lifted, top_fns,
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
                    let nn = syms.intern_owned(format!("{}__hf_{id}", syms.resolve(name)));
                    let renamed = rename_var_in_expr(*inner, syms, name, nn);
                    (nn, renamed)
                } else {
                    (name, *inner)
                };
                return CoreExpr::Let {
                    name: out_name,
                    value,
                    body: Box::new(lower_general_handle(
                        out_inner, syms, handlers, ret, fresh, lifted, top_fns,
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
                        let nn = syms.intern_owned(format!("{}__ha_{id}", syms.resolve(n2)));
                        let rb2 = rename_var_in_expr(*b2, syms, n2, nn);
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
                    lower_general_handle(reassociated, syms, handlers, ret, fresh, lifted, top_fns)
                }
                // `uniquify_binders` keeps the thunk's name out of `inner`.
                CoreExpr::LetThunk {
                    name: thunk,
                    cycle_mode,
                    value: thunk_value,
                    body: thunk_body,
                } => CoreExpr::LetThunk {
                    name: thunk,
                    cycle_mode,
                    value: thunk_value,
                    body: Box::new(lower_general_handle(
                        CoreExpr::Let {
                            name,
                            value: thunk_body,
                            body: inner,
                            purity,
                        },
                        syms,
                        handlers,
                        ret,
                        fresh,
                        lifted,
                        top_fns,
                    )),
                },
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
                    lower_general_handle(reassociated, syms, handlers, ret, fresh, lifted, top_fns)
                }
                val @ (CoreExpr::If { .. } | CoreExpr::Case { .. })
                    if split_first_perform(&val, probe).is_none() =>
                {
                    let pushed = push_let_into_branch_expr(
                        name, val, *inner, purity, syms, fresh, lifted, top_fns,
                    );
                    lower_general_handle(pushed, syms, handlers, ret, fresh, lifted, top_fns)
                }
                val => {
                    let rebuilt = CoreExpr::Let {
                        name,
                        value: Box::new(val),
                        body: inner,
                        purity,
                    };
                    lower_general_handle_split(rebuilt, syms, handlers, ret, fresh, lifted, top_fns)
                }
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if contains_any_perform(&cond) {
                if split_first_perform(&cond, probe).is_none() {
                    let id = *fresh;
                    *fresh += 1;
                    let cv = syms.intern_owned(format!("_hcond_{id}"));
                    let lifted_if = CoreExpr::Let {
                        name: cv,
                        value: cond,
                        body: Box::new(CoreExpr::If {
                            cond: Box::new(CoreExpr::Var(cv)),
                            then_br,
                            else_br,
                        }),
                        purity: Purity::MutOrHostEffect,
                    };
                    return lower_general_handle(
                        lifted_if, syms, handlers, ret, fresh, lifted, top_fns,
                    );
                }
                return lower_general_handle_split(
                    CoreExpr::If {
                        cond,
                        then_br,
                        else_br,
                    },
                    syms,
                    handlers,
                    ret,
                    fresh,
                    lifted,
                    top_fns,
                );
            }
            let (h_owned, ret_tmpl) =
                prepare_for_branch_dist(handlers, ret, syms, fresh, lifted, top_fns);
            CoreExpr::If {
                cond,
                then_br: Box::new(lower_general_handle(
                    *then_br,
                    syms,
                    &h_owned,
                    ret_tmpl.clone(),
                    fresh,
                    lifted,
                    top_fns,
                )),
                else_br: Box::new(lower_general_handle(
                    *else_br, syms, &h_owned, ret_tmpl, fresh, lifted, top_fns,
                )),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if contains_any_perform(&scrutinee) {
                if split_first_perform(&scrutinee, probe).is_none() {
                    let id = *fresh;
                    *fresh += 1;
                    let sv = syms.intern_owned(format!("_hscrut_{id}"));
                    let lifted_case = CoreExpr::Let {
                        name: sv,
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
                        syms,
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
                    syms,
                    handlers,
                    ret,
                    fresh,
                    lifted,
                    top_fns,
                );
            }
            let (h_owned, ret_tmpl) =
                prepare_for_branch_dist(handlers, ret, syms, fresh, lifted, top_fns);
            let avoid = collect_handlers_and_ret_free_vars(&h_owned, &ret_tmpl);
            let new_alts = alts
                .into_iter()
                .map(|mut alt| {
                    for b in &mut alt.bindings {
                        if avoid.contains(b) {
                            let id = *fresh;
                            *fresh += 1;
                            let nb = syms.intern_owned(format!("{}__hc_{id}", syms.resolve(*b)));
                            alt.body = rename_var_in_expr(alt.body, syms, *b, nb);
                            *b = nb;
                        }
                    }
                    CoreAlt {
                        tag: alt.tag,
                        ctor_name: alt.ctor_name,
                        bindings: alt.bindings,
                        body: lower_general_handle(
                            alt.body,
                            syms,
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
                    *d, syms, &h_owned, ret_tmpl, fresh, lifted, top_fns,
                ))
            });
            CoreExpr::Case {
                scrutinee,
                alts: new_alts,
                default: new_def,
            }
        }
        other => lower_general_handle_split(other, syms, handlers, ret, fresh, lifted, top_fns),
    }
}

pub(super) fn lower_general_handle_split(
    body: CoreExpr,
    syms: &mut SymTable,
    handlers: &[CoreHandler],
    ret: Option<(SymId, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let k_param = syms.intern_owned(format!("_karg_{id}"));
    let Some((eff, op, args, cont_body)) = split_first_perform(&body, k_param) else {
        return match lift_first_nested_effect_subexpr(body, syms, fresh) {
            Ok(normalized) => {
                lower_general_handle(normalized, syms, handlers, ret, fresh, lifted, top_fns)
            }
            Err(orig_body) => wrap_ret(orig_body, ret),
        };
    };

    let Some(h) = handlers.iter().find(|h| h.op == op) else {
        return CoreExpr::Let {
            name: k_param,
            value: Box::new(CoreExpr::Perform {
                eff,
                op,
                effect_key: None,
                args,
            }),
            body: Box::new(lower_general_handle(
                cont_body, syms, handlers, ret, fresh, lifted, top_fns,
            )),
            purity: Purity::MutOrHostEffect,
        };
    };

    if count_resumes(&h.body) == 0 {
        return bind_handler_params(
            &h.params,
            args,
            h.body.clone(),
            syms,
            &BTreeSet::new(),
            fresh,
        );
    }

    let cont_final = lower_general_handle(cont_body, syms, handlers, ret, fresh, lifted, top_fns);

    let mut free_vars = BTreeSet::new();
    collect_free_vars(&cont_final, &mut free_vars);
    free_vars.remove(&k_param);
    let mut captures: Vec<SymId> = free_vars
        .into_iter()
        .filter(|id| !top_fns.contains(syms.resolve(*id)))
        .collect();
    captures.sort_by_key(|&id| syms.resolve(id));

    let cont_fn_name = format!("_kcont_{id}");
    let cont_fn_sym = syms.intern(&cont_fn_name);
    let mut cont_params: Vec<String> = captures
        .iter()
        .map(|&id| syms.resolve(id).to_owned())
        .collect();
    cont_params.push(syms.resolve(k_param).to_owned());
    let cont_param_types = vec![ValType::Unknown; cont_params.len()];
    top_fns.insert(cont_fn_name.clone());
    lifted.push(CoreFunc {
        name: cont_fn_name,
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

    let cap_set: BTreeSet<SymId> = captures.iter().copied().collect();
    let cap_exprs: Vec<CoreExpr> = captures.into_iter().map(CoreExpr::Var).collect();
    let h_body = replace_resume_with_cont(h.body.clone(), cont_fn_sym, &cap_exprs);
    bind_handler_params(&h.params, args, h_body, syms, &cap_set, fresh)
}

pub(super) fn lift_first_nested_effect_subexpr(
    expr: CoreExpr,
    syms: &mut SymTable,
    fresh: &mut usize,
) -> Result<CoreExpr, CoreExpr> {
    let probe = syms.intern("_probe");
    let pull_sub = |sub: &CoreExpr| -> bool {
        contains_any_perform(sub) && split_first_perform(sub, probe).is_none()
    };
    fn wrap_let(
        sub: CoreExpr,
        syms: &mut SymTable,
        fresh: &mut usize,
        rebuild: impl FnOnce(CoreExpr) -> CoreExpr,
    ) -> CoreExpr {
        let id = *fresh;
        *fresh += 1;
        let v = syms.intern_owned(format!("_hsub_{id}"));
        CoreExpr::Let {
            name: v,
            value: Box::new(sub),
            body: Box::new(rebuild(CoreExpr::Var(v))),
            purity: Purity::MutOrHostEffect,
        }
    }
    fn pull_from_vec(
        mut items: Vec<CoreExpr>,
        syms: &mut SymTable,
        probe: SymId,
        fresh: &mut usize,
        rebuild: impl FnOnce(Vec<CoreExpr>) -> CoreExpr,
    ) -> Result<CoreExpr, CoreExpr> {
        let Some(pos) = items
            .iter()
            .position(|sub| contains_any_perform(sub) && split_first_perform(sub, probe).is_none())
        else {
            return Err(rebuild(items));
        };
        let id = *fresh;
        *fresh += 1;
        let v = syms.intern_owned(format!("_hsub_{id}"));
        let place = variable_for_operand(&items[pos], v);
        let sub = std::mem::replace(&mut items[pos], place);
        Ok(CoreExpr::Let {
            name: v,
            value: Box::new(sub),
            body: Box::new(rebuild(items)),
            purity: Purity::MutOrHostEffect,
        })
    }

    match expr {
        CoreExpr::HostCall { eff, op, args } => pull_from_vec(args, syms, probe, fresh, |a| {
            CoreExpr::HostCall { eff, op, args: a }
        }),
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => pull_from_vec(args, syms, probe, fresh, |a| CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args: a,
        }),
        CoreExpr::Prim { op, kind, args } => pull_from_vec(args, syms, probe, fresh, |a| {
            CoreExpr::Prim { op, kind, args: a }
        }),
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => pull_from_vec(fields, syms, probe, fresh, |f| CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields: f,
        }),
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => pull_from_vec(args, syms, probe, fresh, |a| CoreExpr::App {
            func,
            args: a,
            is_tail,
        }),
        CoreExpr::BuiltinCall { name, args } => pull_from_vec(args, syms, probe, fresh, |a| {
            CoreExpr::BuiltinCall { name, args: a }
        }),
        CoreExpr::Closure { func, captures } => pull_from_vec(captures, syms, probe, fresh, |c| {
            CoreExpr::Closure { func, captures: c }
        }),
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if pull_sub(&closure) {
                Ok(wrap_let(*closure, syms, fresh, |c| CoreExpr::CallClosure {
                    closure: Box::new(c),
                    args,
                    is_tail,
                }))
            } else {
                pull_from_vec(args, syms, probe, fresh, |a| CoreExpr::CallClosure {
                    closure,
                    args: a,
                    is_tail,
                })
            }
        }
        CoreExpr::Force(inner) => {
            if contains_any_perform(&inner) {
                Ok(wrap_let(*inner, syms, fresh, |c| {
                    CoreExpr::Force(Box::new(c))
                }))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => match lift_first_nested_effect_subexpr(*value, syms, fresh) {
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

pub(super) type SplitPerform = (Option<SymId>, SymId, Vec<CoreExpr>, CoreExpr);

pub(super) fn split_perform_in_vec(
    items: &[CoreExpr],
    hole_var: SymId,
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
            | CoreExpr::MakeEffectWitness { .. }
    )
}

fn mentions_var(args: &[CoreExpr], name: SymId) -> bool {
    let mut free = BTreeSet::new();
    for a in args {
        collect_free_vars(a, &mut free);
    }
    free.contains(&name)
}

pub(super) fn split_first_perform(expr: &CoreExpr, hole_var: SymId) -> Option<SplitPerform> {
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
                    eff: *eff,
                    op: *op,
                    args: new_args,
                },
            ))
        }
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => {
            if let Some((idx, (ieff, iop, iargs, new_a))) = split_perform_in_vec(args, hole_var) {
                let mut new_args = args.clone();
                new_args[idx] = new_a;
                return Some((
                    ieff,
                    iop,
                    iargs,
                    CoreExpr::Perform {
                        eff: *eff,
                        op: *op,
                        effect_key: effect_key.clone(),
                        args: new_args,
                    },
                ));
            }
            Some((*eff, *op, args.clone(), CoreExpr::Var(hole_var)))
        }
        CoreExpr::Prim { op, kind, args } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Prim {
                    op: *op,
                    kind: *kind,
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
                    ctor_name: *ctor_name,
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
                    func: *func,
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
                    name: *name,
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
                    func: *func,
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
                        name: *name,
                        value: Box::new(new_val),
                        body: body.clone(),
                        purity: *purity,
                    },
                ));
            }
            if !contains_any_perform(value) && is_trivial_pure_for_let(value) {
                let (eff, op, args, new_body) = split_first_perform(body, hole_var)?;
                // The arguments move out of the binding.
                if mentions_var(&args, *name) {
                    return None;
                }
                return Some((
                    eff,
                    op,
                    args,
                    CoreExpr::Let {
                        name: *name,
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
            if mentions_var(&args, *name) {
                return None;
            }
            Some((
                eff,
                op,
                args,
                CoreExpr::LetThunk {
                    name: *name,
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
    cont_fn: SymId,
    captures: &[CoreExpr],
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Resume(arg) => {
            let mut call_args = captures.to_vec();
            call_args.push(*arg);
            CoreExpr::App {
                func: cont_fn,
                args: call_args,
                is_tail: false,
            }
        }
        other => other,
    })
}

pub(super) fn ensure_eff_runtime_helpers(
    lifted: &mut Vec<CoreFunc>,
    syms: &mut SymTable,
    ctors: &mut SymIdMap<CtorInfo>,
    keyed_layout: bool,
    effect_thunks: bool,
) {
    if effect_thunks {
        add_suspend_helpers(lifted, syms, ctors, keyed_layout);
    }
    insert_internal_ctor(
        syms,
        ctors,
        "__EffDone",
        TAG_EFF_DONE,
        &["val"],
        &[ValType::Unknown],
    );
    insert_internal_ctor(
        syms,
        ctors,
        "__EffRawCtx",
        TAG_EFF_RAW_CTX,
        &["deep", "shallow"],
        &[ValType::Unknown, ValType::Unknown],
    );
    let (names, types): (Vec<&str>, Vec<ValType>) = [("op_id", ValType::Scalar)]
        .into_iter()
        .chain(keyed_layout.then_some(("key", ValType::Unknown)))
        .chain([("args", ValType::Unknown), ("cont", ValType::HeapPtr)])
        .chain(effect_thunks.then_some(("busy", ValType::HeapPtr)))
        .unzip();
    insert_internal_ctor(syms, ctors, "__EffYield", TAG_EFF_YIELD, &names, &types);

    let eff_done = syms.intern("__EffDone");
    let eff_yield = syms.intern("__EffYield");
    let eff_bind = syms.intern("__eff_bind");
    let eff_compose = syms.intern("__eff_compose");

    if !lifted.iter().any(|f| f.name == "__eff_id") {
        let eff_v = syms.intern("__eff_v");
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
                ctor_name: eff_done,
                fields: vec![CoreExpr::Var(eff_v)],
            },
        });
    }

    // `mark_effect_calls` made the name if a call needs it.
    if syms.get("__eff_unwrap").is_some() && !lifted.iter().any(|f| f.name == "__eff_unwrap") {
        let eff_b = syms.intern("__eff_b");
        let eff_v = syms.intern("__eff_v");
        lifted.push(CoreFunc {
            name: "__eff_unwrap".to_owned(),
            is_pub: false,
            params: vec!["__eff_b".to_owned()],
            param_types: vec![ValType::HeapPtr],
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(eff_b)),
                alts: vec![CoreAlt {
                    tag: TAG_EFF_DONE,
                    ctor_name: eff_done,
                    bindings: vec![eff_v],
                    body: CoreExpr::Var(eff_v),
                }],
                default: None,
            },
        });
    }

    if !lifted.iter().any(|f| f.name == "__eff_bind") {
        let eff_b = syms.intern("__eff_b");
        let eff_k = syms.intern("__eff_k");
        let eff_val = syms.intern("__eff_val");
        let eff_op = syms.intern("__eff_op");
        let eff_key = syms.intern("__eff_key");
        let eff_args = syms.intern("__eff_args");
        let eff_kin = syms.intern("__eff_kin");
        let eff_busy = effect_thunks.then(|| syms.intern("__eff_busy"));
        let bind_body = CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(eff_b)),
            alts: vec![
                CoreAlt {
                    tag: TAG_EFF_DONE,
                    ctor_name: eff_done,
                    bindings: vec![eff_val],
                    body: CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(eff_k)),
                        args: vec![CoreExpr::Var(eff_val)],
                        is_tail: true,
                    },
                },
                CoreAlt {
                    tag: TAG_EFF_YIELD,
                    ctor_name: eff_yield,
                    bindings: if keyed_layout {
                        vec![eff_op, eff_key, eff_args, eff_kin]
                    } else {
                        vec![eff_op, eff_args, eff_kin]
                    }
                    .into_iter()
                    .chain(eff_busy)
                    .collect(),
                    body: CoreExpr::MakeCon {
                        tag: TAG_EFF_YIELD,
                        ctor_name: eff_yield,
                        fields: {
                            let mut fields = vec![CoreExpr::Var(eff_op)];
                            if keyed_layout {
                                fields.push(CoreExpr::Var(eff_key));
                            }
                            fields.push(CoreExpr::Var(eff_args));
                            fields.push(CoreExpr::Closure {
                                func: eff_compose,
                                captures: vec![CoreExpr::Var(eff_kin), CoreExpr::Var(eff_k)],
                            });
                            fields.extend(eff_busy.map(CoreExpr::Var));
                            fields
                        },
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
        let eff_kin = syms.intern("__eff_kin");
        let eff_k = syms.intern("__eff_k");
        let eff_rv = syms.intern("__eff_rv");
        let eff_next = syms.intern("__eff_next");
        let comp_body = CoreExpr::Let {
            name: eff_next,
            value: Box::new(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(eff_kin)),
                args: vec![CoreExpr::Var(eff_rv)],
                is_tail: false,
            }),
            body: Box::new(CoreExpr::App {
                func: eff_bind,
                args: vec![CoreExpr::Var(eff_next), CoreExpr::Var(eff_k)],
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

/// The numbers of arguments of the closures that the functions `callers` may call.
fn closure_arities(
    program: &CoreProgram,
    fn_syms: &SymTable,
    targets: &[BitSet],
    callers: &BitSet,
) -> BTreeSet<usize> {
    let mut called = BitSet::with_bits(targets.len());
    for caller in callers.iter() {
        called.union_with(&targets[caller]);
    }
    let params: BTreeMap<&str, usize> = (program.funcs.iter())
        .map(|f| (f.name.as_str(), f.params.len()))
        .collect();
    let mut arities = BTreeSet::new();
    for f in &program.funcs {
        walk_exprs(&f.body, &mut |e| {
            if let CoreExpr::Closure { func, captures } = e {
                let name = program.syms.resolve(*func);
                if fn_syms
                    .get(name)
                    .is_some_and(|id| called.contains(id.as_usize()))
                    && let Some(params) = params.get(name)
                {
                    arities.insert(params.saturating_sub(captures.len()));
                }
            }
        });
    }
    arities
}

fn max_closure_args(program: &CoreProgram) -> usize {
    let mut max = 1;
    for f in &program.funcs {
        walk_exprs(&f.body, &mut |e| {
            if let CoreExpr::CallClosure { args, .. } = e {
                max = max.max(args.len());
            }
        });
    }
    max
}

fn has_thunks(program: &CoreProgram) -> bool {
    let mut found = false;
    for f in &program.funcs {
        walk_exprs(&f.body, &mut |e| {
            found |= matches!(
                e,
                CoreExpr::LetThunk { .. } | CoreExpr::LetRec { .. } | CoreExpr::Force(_)
            );
        });
    }
    found
}

fn apply_name(args: usize) -> String {
    format!("__eff_apply_{args}")
}

/// Calls a closure that returns an `__EffDone` or `__EffYield` cell when it has all of its
/// arguments. A call with fewer arguments returns a plain closure, and a call with more passes
/// the rest to the value in the cell, so `__eff_apply_<n>` calls a closure that may take another
/// number of arguments.
fn call_bounce_closure(
    closure: CoreExpr,
    args: Vec<CoreExpr>,
    is_tail: bool,
    arities: &BTreeSet<usize>,
    syms: &mut SymTable,
) -> CoreExpr {
    // The rest of a computation that a handler receives always takes one argument.
    let rest = matches!(&closure, CoreExpr::Var(v) if syms.resolve(*v).starts_with("__eff_hk_"));
    if rest || arities.iter().all(|&n| n == args.len()) {
        return CoreExpr::CallClosure {
            closure: Box::new(closure),
            args,
            is_tail,
        };
    }
    CoreExpr::App {
        func: syms.intern_owned(apply_name(args.len())),
        args: std::iter::once(closure).chain(args).collect(),
        is_tail,
    }
}

/// Makes `__eff_apply_<n>(f, a..)` and `__eff_apply_rest_<n>(a.., f)`, which has the arguments of
/// a continuation, for the numbers of arguments that the calls use.
fn add_apply_helpers(max_args: usize, lazy: bool, lifted: &mut Vec<CoreFunc>, syms: &mut SymTable) {
    // `call_bounce_closure` made the name if a call needs it.
    let first = usize::from(syms.get(&apply_name(0)).is_none());
    let Some(used) = (first..=max_args)
        .rev()
        .find(|&n| syms.get(&apply_name(n)).is_some())
    else {
        return;
    };
    let func = |name: String, params: Vec<String>, body: CoreExpr| CoreFunc {
        name,
        is_pub: false,
        param_types: vec![ValType::Unknown; params.len()],
        params,
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::PartialPure,
        body,
    };
    let eff_done = syms.intern("__EffDone");
    let eff_bind = syms.intern("__eff_bind");
    let (f, g, missing) = (
        syms.intern("__eff_f"),
        syms.intern("__eff_g"),
        syms.intern("__eff_missing"),
    );
    for n in first..=used {
        let names: Vec<String> = (0..n).map(|i| format!("__eff_a{i}")).collect();
        let args: Vec<CoreExpr> = names
            .iter()
            .map(|a| CoreExpr::Var(syms.intern(a)))
            .collect();
        let call = |args: &[CoreExpr], is_tail| CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(g)),
            args: args.to_vec(),
            is_tail,
        };
        let is = |op, k: usize, then_br, else_br| CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(missing), CoreExpr::IntLit(k as i64)],
            }),
            then_br: Box::new(then_br),
            else_br: Box::new(else_br),
        };
        let mut body = call(&args, true);
        for k in 1..n {
            let rest = CoreExpr::Closure {
                func: syms.intern_owned(format!("__eff_apply_rest_{}", n - k)),
                captures: args[k..].to_vec(),
            };
            let more = CoreExpr::App {
                func: eff_bind,
                args: vec![call(&args[..k], false), rest],
                is_tail: true,
            };
            body = is(PrimOp::Eq, k, more, body);
        }
        let partial = CoreExpr::MakeCon {
            tag: TAG_EFF_DONE,
            ctor_name: eff_done,
            fields: vec![call(&args, false)],
        };
        body = is(
            PrimOp::Eq,
            n,
            call(&args, true),
            is(PrimOp::Gt, n, partial, body),
        );
        let function = CoreExpr::Var(f);
        let body = CoreExpr::Let {
            name: g,
            value: Box::new(if lazy {
                CoreExpr::Force(Box::new(function))
            } else {
                function
            }),
            body: Box::new(CoreExpr::Let {
                name: missing,
                value: Box::new(CoreExpr::Prim {
                    op: PrimOp::ClosureArity,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(g)],
                }),
                body: Box::new(body),
                purity: Purity::TotalPure,
            }),
            purity: Purity::PartialPure,
        };
        let params = std::iter::once("__eff_f".to_owned())
            .chain(names.iter().cloned())
            .collect();
        lifted.push(func(apply_name(n), params, body));
        if n > 0 && n < used {
            let params = names.into_iter().chain(["__eff_f".to_owned()]).collect();
            let apply = CoreExpr::App {
                func: syms.intern_owned(apply_name(n)),
                args: std::iter::once(CoreExpr::Var(f)).chain(args).collect(),
                is_tail: true,
            };
            lifted.push(func(format!("__eff_apply_rest_{n}"), params, apply));
        }
    }
}

pub(super) fn expr_needs_bounce(
    expr: &CoreExpr,
    syms: &SymTable,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args
            .iter()
            .any(|a| expr_needs_bounce(a, syms, bounce_funcs, has_bounce_closures)),
        CoreExpr::Perform { .. } => true,
        CoreExpr::App { func, args, .. } => {
            bounce_funcs.contains(syms.resolve(*func))
                || args
                    .iter()
                    .any(|a| expr_needs_bounce(a, syms, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_needs_bounce(closure, syms, bounce_funcs, has_bounce_closures)
                || args
                    .iter()
                    .any(|a| expr_needs_bounce(a, syms, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_needs_bounce(value, syms, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(body, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| expr_needs_bounce(&b.value, syms, bounce_funcs, has_bounce_closures))
                || expr_needs_bounce(body, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_needs_bounce(e, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| expr_needs_bounce(a, syms, bounce_funcs, has_bounce_closures)),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_needs_bounce(cond, syms, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(then_br, syms, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(else_br, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_needs_bounce(scrutinee, syms, bounce_funcs, has_bounce_closures)
                || alts
                    .iter()
                    .any(|a| expr_needs_bounce(&a.body, syms, bounce_funcs, has_bounce_closures))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_needs_bounce(d, syms, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_needs_bounce(body, syms, bounce_funcs, has_bounce_closures)
                || handlers
                    .iter()
                    .any(|h| expr_needs_bounce(&h.body, syms, bounce_funcs, has_bounce_closures))
                || ret.as_ref().is_some_and(|(_, r)| {
                    expr_needs_bounce(r, syms, bounce_funcs, has_bounce_closures)
                })
        }
        CoreExpr::Throw(e) => expr_needs_bounce(e, syms, bounce_funcs, has_bounce_closures),
        CoreExpr::While { cond, body } => {
            expr_needs_bounce(cond, syms, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(body, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_needs_bounce(body, syms, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(handler, syms, bounce_funcs, has_bounce_closures)
        }
        _ => false,
    }
}

pub(super) struct BounceCtx<'a> {
    effect_thunks: bool,
    syms: &'a mut SymTable,
    bounce_funcs: &'a mut BTreeSet<String>,
    handle_dispatch_funcs: &'a BTreeSet<String>,
    op_ids: &'a BTreeMap<String, i64>,
    has_bounce_closures: bool,
    closure_arities: &'a BTreeSet<usize>,
    top_fns: &'a mut BTreeSet<String>,
    keyed_layout: bool,
}

pub(super) fn bounce_transform_expr(
    expr: CoreExpr,
    ctx: &mut BounceCtx<'_>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    if !expr_needs_bounce(&expr, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures) {
        let eff_done = ctx.syms.intern("__EffDone");
        return CoreExpr::MakeCon {
            tag: TAG_EFF_DONE,
            ctor_name: eff_done,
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
            if !expr_needs_bounce(&value, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
                    purity,
                }
            } else {
                let lhs = bounce_transform_expr(*value, ctx, fresh, lifted);
                let lhs = match cell_of_value(name, ctx.syms) {
                    Some(cell) => CoreExpr::App {
                        func: ctx.syms.intern("__et_settle"),
                        args: vec![lhs, CoreExpr::Var(cell)],
                        is_tail: false,
                    },
                    None => lhs,
                };
                bind_bounce(lhs, name, *body, ctx, fresh, lifted)
            }
        }
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings: bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    // A binding is a value or a thunk without an effect (ADR 0472).
                    value: if ctx.effect_thunks {
                        b.value
                    } else {
                        bounce_transform_expr(b.value, ctx, fresh, lifted)
                    },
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
            if !expr_needs_bounce(&value, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures) {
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
            if !expr_needs_bounce(&cond, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::If {
                    cond,
                    then_br: Box::new(bounce_transform_expr(*then_br, ctx, fresh, lifted)),
                    else_br: Box::new(bounce_transform_expr(*else_br, ctx, fresh, lifted)),
                }
            } else {
                let id = *fresh;
                *fresh += 1;
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let lhs = bounce_transform_expr(*cond, ctx, fresh, lifted);
                bind_bounce(
                    lhs,
                    hole,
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
            if !expr_needs_bounce(
                &scrutinee,
                ctx.syms,
                ctx.bounce_funcs,
                ctx.has_bounce_closures,
            ) {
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
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let lhs = bounce_transform_expr(*scrutinee, ctx, fresh, lifted);
                bind_bounce(
                    lhs,
                    hole,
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
            if let Some(pos) = args.iter().position(|a| {
                expr_needs_bounce(a, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures)
            }) {
                let id = *fresh;
                *fresh += 1;
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole));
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
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => {
            if let Some(pos) = args.iter().position(|a| {
                expr_needs_bounce(a, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures)
            }) {
                let id = *fresh;
                *fresh += 1;
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::Perform {
                        eff,
                        op,
                        effect_key,
                        args: new_args,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            let Some(&op_id) = ctx.op_ids.get(ctx.syms.resolve(op)) else {
                return CoreExpr::Perform {
                    eff,
                    op,
                    effect_key,
                    args,
                };
            };
            let args_pack = match args.len() {
                0 => CoreExpr::IntLit(0),
                1 => args.into_iter().next().unwrap_or(CoreExpr::IntLit(0)),
                _ => CoreExpr::MakeCon {
                    tag: TAG_EFF_ARGS,
                    ctor_name: ctx.syms.intern("__EffArgs"),
                    fields: args,
                },
            };
            CoreExpr::MakeCon {
                tag: TAG_EFF_YIELD,
                ctor_name: ctx.syms.intern("__EffYield"),
                fields: {
                    let mut fields = vec![CoreExpr::IntLit(op_id)];
                    if ctx.keyed_layout {
                        fields.push(
                            effect_key
                                .as_ref()
                                .map(|key| key_expr(ctx.syms, &[], key))
                                .unwrap_or(CoreExpr::IntLit(0)),
                        );
                    }
                    fields.push(args_pack);
                    fields.push(CoreExpr::Closure {
                        func: ctx.syms.intern("__eff_id"),
                        captures: Vec::new(),
                    });
                    fields.extend(ctx.effect_thunks.then(|| no_tokens(ctx.syms)));
                    fields
                },
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if ctx.handle_dispatch_funcs.contains(ctx.syms.resolve(func)) {
                return if ctx.bounce_funcs.contains(ctx.syms.resolve(func)) {
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }
                } else {
                    CoreExpr::MakeCon {
                        tag: TAG_EFF_DONE,
                        ctor_name: ctx.syms.intern("__EffDone"),
                        fields: vec![CoreExpr::App {
                            func,
                            args,
                            is_tail,
                        }],
                    }
                };
            }
            if let Some(pos) = args.iter().position(|a| {
                expr_needs_bounce(a, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures)
            }) {
                let id = *fresh;
                *fresh += 1;
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole));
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
            if ctx.bounce_funcs.contains(ctx.syms.resolve(func)) {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            } else {
                CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: ctx.syms.intern("__EffDone"),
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
            if expr_needs_bounce(
                &closure,
                ctx.syms,
                ctx.bounce_funcs,
                ctx.has_bounce_closures,
            ) {
                let id = *fresh;
                *fresh += 1;
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let lhs = bounce_transform_expr(*closure, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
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
            if let Some(pos) = args.iter().position(|a| {
                expr_needs_bounce(a, ctx.syms, ctx.bounce_funcs, ctx.has_bounce_closures)
            }) {
                let id = *fresh;
                *fresh += 1;
                let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole));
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
                call_bounce_closure(*closure, args, is_tail, ctx.closure_arities, ctx.syms)
            } else {
                CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: ctx.syms.intern("__EffDone"),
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
            let hole = ctx.syms.intern_owned(format!("__eff_h_{id}"));
            let lhs = bounce_transform_expr(*e, ctx, fresh, lifted);
            bind_bounce(
                lhs,
                hole,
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
                if let Some(id) = ctx.syms.get(tf) {
                    fv.remove(&id);
                }
            }
            let mut cap_ids: Vec<SymId> = fv.into_iter().collect();
            cap_ids.sort_by_key(|&id| ctx.syms.resolve(id));
            let caps: Vec<String> = cap_ids
                .iter()
                .map(|&id| ctx.syms.resolve(id).to_owned())
                .collect();
            let cap_exprs: Vec<CoreExpr> = cap_ids.into_iter().map(CoreExpr::Var).collect();

            let id = *fresh;
            *fresh += 1;
            let while_fn = format!("__eff_while_{id}");
            let while_sym = ctx.syms.intern(&while_fn);
            ctx.bounce_funcs.insert(while_fn.clone());
            ctx.top_fns.insert(while_fn.clone());

            let loop_raw = CoreExpr::If {
                cond,
                then_br: Box::new(CoreExpr::Let {
                    name: ctx.syms.intern_owned(format!("__eff_wu_{id}")),
                    value: body,
                    body: Box::new(CoreExpr::App {
                        func: while_sym,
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
                name: while_fn,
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
                func: while_sym,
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
                if let Some(id) = ctx.syms.get(tf) {
                    fv.remove(&id);
                }
            }
            let mut cap_ids: Vec<SymId> = fv.into_iter().collect();
            cap_ids.sort_by_key(|&id| ctx.syms.resolve(id));
            let caps: Vec<String> = cap_ids
                .iter()
                .map(|&id| ctx.syms.resolve(id).to_owned())
                .collect();
            let cap_exprs: Vec<CoreExpr> = cap_ids.into_iter().map(CoreExpr::Var).collect();

            let id = *fresh;
            *fresh += 1;
            let guard_fn = format!("__eff_try_guard_{id}");
            let guard_sym = ctx.syms.intern(&guard_fn);
            let cont_fn = format!("__eff_try_cont_{id}");
            let cont_sym = ctx.syms.intern(&cont_fn);
            ctx.top_fns.insert(guard_fn.clone());
            ctx.top_fns.insert(cont_fn.clone());

            let b_var = format!("__eff_tb_{id}");
            let b_sym = ctx.syms.intern(&b_var);
            let dv = ctx.syms.intern_owned(format!("__eff_td_{id}"));
            let opv = ctx.syms.intern_owned(format!("__eff_top_{id}"));
            let keyv = ctx.syms.intern_owned(format!("__eff_tkey_{id}"));
            let argv = ctx.syms.intern_owned(format!("__eff_targs_{id}"));
            let kinv_name = format!("__eff_tkin_{id}");
            let kinv = ctx.syms.intern(&kinv_name);
            let busyv = ctx
                .effect_thunks
                .then(|| ctx.syms.intern_owned(format!("__eff_tbusy_{id}")));
            let rvv_name = format!("__eff_trv_{id}");
            let rvv = ctx.syms.intern(&rvv_name);

            let mut cont_caps = cap_exprs.clone();
            cont_caps.push(CoreExpr::Var(kinv));

            let guard_body = CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(b_sym)),
                alts: vec![
                    CoreAlt {
                        tag: TAG_EFF_DONE,
                        ctor_name: ctx.syms.intern("__EffDone"),
                        bindings: vec![dv],
                        body: CoreExpr::MakeCon {
                            tag: TAG_EFF_DONE,
                            ctor_name: ctx.syms.intern("__EffDone"),
                            fields: vec![CoreExpr::Var(dv)],
                        },
                    },
                    CoreAlt {
                        tag: TAG_EFF_YIELD,
                        ctor_name: ctx.syms.intern("__EffYield"),
                        bindings: if ctx.keyed_layout {
                            vec![opv, keyv, argv, kinv]
                        } else {
                            vec![opv, argv, kinv]
                        }
                        .into_iter()
                        .chain(busyv)
                        .collect(),
                        body: CoreExpr::MakeCon {
                            tag: TAG_EFF_YIELD,
                            ctor_name: ctx.syms.intern("__EffYield"),
                            fields: {
                                let mut fields = vec![CoreExpr::Var(opv)];
                                if ctx.keyed_layout {
                                    fields.push(CoreExpr::Var(keyv));
                                }
                                fields.push(CoreExpr::Var(argv));
                                fields.push(CoreExpr::Closure {
                                    func: cont_sym,
                                    captures: cont_caps,
                                });
                                fields.extend(busyv.map(CoreExpr::Var));
                                fields
                            },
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
                name: guard_fn,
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

            // Only the rest of the body runs under the catch again. The rest of the handler
            // does not, so the guard is inside the `TryCatch`.
            let guarded = |body: CoreExpr, handler: CoreExpr| {
                let mut args = cap_exprs.clone();
                args.push(body);
                CoreExpr::TryCatch {
                    body: Box::new(CoreExpr::App {
                        func: guard_sym,
                        args,
                        is_tail: false,
                    }),
                    catch_var,
                    handler: Box::new(handler),
                }
            };
            let cont_body = guarded(
                CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(kinv)),
                    args: vec![CoreExpr::Var(rvv)],
                    is_tail: false,
                },
                handler_bounce.clone(),
            );
            let mut cont_params = caps;
            cont_params.push(kinv_name);
            cont_params.push(rvv_name);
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

            guarded(body_bounce, handler_bounce)
        }
        other => {
            match split_first_bounce_subexpr(
                other,
                ctx.syms,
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
                    ctor_name: ctx.syms.intern("__EffDone"),
                    fields: vec![unsplit],
                },
            }
        }
    }
}

pub(super) fn split_first_bounce_subexpr(
    expr: CoreExpr,
    syms: &mut SymTable,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
    fresh: &mut usize,
) -> Result<(CoreExpr, (SymId, CoreExpr)), CoreExpr> {
    let pick = |items: Vec<CoreExpr>,
                rebuild: &dyn Fn(Vec<CoreExpr>) -> CoreExpr,
                syms: &mut SymTable,
                fresh: &mut usize|
     -> Result<(CoreExpr, (SymId, CoreExpr)), CoreExpr> {
        let Some(pos) = items
            .iter()
            .position(|a| expr_needs_bounce(a, syms, bounce_funcs, has_bounce_closures))
        else {
            return Err(rebuild(items));
        };
        let id = *fresh;
        *fresh += 1;
        let hole = syms.intern_owned(format!("__eff_h_{id}"));
        let mut new_items = items;
        let place = variable_for_operand(&new_items[pos], hole);
        let sub = std::mem::replace(&mut new_items[pos], place);
        Ok((sub, (hole, rebuild(new_items))))
    };

    match expr {
        CoreExpr::Prim { op, kind, args } => {
            pick(args, &|a| CoreExpr::Prim { op, kind, args: a }, syms, fresh)
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => pick(
            fields,
            &|f| CoreExpr::MakeCon {
                tag,
                ctor_name,
                fields: f,
            },
            syms,
            fresh,
        ),
        CoreExpr::BuiltinCall { name, args } => pick(
            args,
            &|a| CoreExpr::BuiltinCall { name, args: a },
            syms,
            fresh,
        ),
        CoreExpr::Closure { func, captures } => pick(
            captures,
            &|c| CoreExpr::Closure { func, captures: c },
            syms,
            fresh,
        ),
        CoreExpr::Jump { name, args } => {
            pick(args, &|a| CoreExpr::Jump { name, args: a }, syms, fresh)
        }
        CoreExpr::Force(inner) => {
            if expr_needs_bounce(&inner, syms, bounce_funcs, has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = syms.intern_owned(format!("__eff_h_{id}"));
                Ok((
                    *inner,
                    (hole, CoreExpr::Force(Box::new(CoreExpr::Var(hole)))),
                ))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Resume(inner) => {
            if expr_needs_bounce(&inner, syms, bounce_funcs, has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = syms.intern_owned(format!("__eff_h_{id}"));
                Ok((
                    *inner,
                    (hole, CoreExpr::Resume(Box::new(CoreExpr::Var(hole)))),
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
    var: SymId,
    rhs: CoreExpr,
    ctx: &mut BounceCtx<'_>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    let rhs_bounce = bounce_transform_expr(rhs, ctx, fresh, lifted);
    let mut fv = BTreeSet::new();
    collect_free_vars(&rhs_bounce, &mut fv);
    fv.remove(&var);
    let mut caps: Vec<SymId> = fv
        .into_iter()
        .filter(|id| !ctx.top_fns.contains(ctx.syms.resolve(*id)))
        .collect();
    caps.sort_by_key(|&id| ctx.syms.resolve(id));

    let id = *fresh;
    *fresh += 1;
    let k_fn = format!("__eff_k_{id}");
    let k_fn_sym = ctx.syms.intern(&k_fn);
    let mut params: Vec<String> = caps
        .iter()
        .map(|&id| ctx.syms.resolve(id).to_owned())
        .collect();
    params.push(ctx.syms.resolve(var).to_owned());
    let param_types = vec![ValType::Unknown; params.len()];
    lifted.push(CoreFunc {
        name: k_fn,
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

    let captures: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
    let k_clo = CoreExpr::Closure {
        func: k_fn_sym,
        captures: captures.clone(),
    };
    let eff_bind = ctx.syms.intern("__eff_bind");
    let bind = |bounce| CoreExpr::App {
        func: eff_bind,
        args: vec![bounce, k_clo],
        is_tail: false,
    };
    if !ctx.effect_thunks {
        return bind(lhs_bounce);
    }
    // A request that only can perform makes ordinary recursive functions yield. Their recursion
    // must not hide in a closure, where it would use the stack.
    let mut b = Build {
        syms: ctx.syms,
        fresh,
    };
    let [bounce, value] = ["__et_b_", "__et_w_"].map(|prefix| b.fresh(prefix));
    let next = CoreExpr::App {
        func: k_fn_sym,
        args: captures.into_iter().chain([CoreExpr::Var(value)]).collect(),
        is_tail: false,
    };
    let done = b.alt("__EffDone", TAG_EFF_DONE, vec![value], next);
    let by_state = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(bounce)),
        alts: vec![done],
        default: Some(Box::new(bind(CoreExpr::Var(bounce)))),
    };
    CoreExpr::Let {
        name: bounce,
        purity: infer_expr_purity(&lhs_bounce),
        value: Box::new(lhs_bounce),
        body: Box::new(by_state),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_handle_on_bounce(
    body: CoreExpr,
    syms: &mut SymTable,
    handlers: &[CoreHandler],
    ret: Option<(SymId, Box<CoreExpr>)>,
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
    let handle_fn_sym = syms.intern(&handle_fn);
    top_fns.insert(handle_fn.clone());
    handle_dispatch_funcs.insert(handle_fn.clone());
    if returns_bounce {
        bounce_returning_funcs.insert(handle_fn.clone());
    }

    let body_bounce = {
        let mut bctx = BounceCtx {
            effect_thunks: info.effect_thunks.is_some(),
            syms,
            bounce_funcs: bounce_returning_funcs,
            handle_dispatch_funcs,
            op_ids: &info.op_ids,
            has_bounce_closures,
            closure_arities: &info.closure_arities,
            top_fns,
            keyed_layout: info.keyed_layout,
        };
        bounce_transform_expr(body, &mut bctx, fresh, lifted)
    };

    let fv = collect_handlers_and_ret_free_vars(handlers, &ret);
    let caps: Vec<SymId> = fv
        .into_iter()
        .filter(|id| !top_fns.contains(syms.resolve(*id)))
        .collect();
    let cap_set: BTreeSet<SymId> = caps.iter().copied().collect();
    let cap_exprs: Vec<CoreExpr> = caps.iter().copied().map(CoreExpr::Var).collect();

    let bounce_var_name = format!("__eff_hb_{id}");
    let bounce_var = syms.intern(&bounce_var_name);
    let done_var = syms.intern_owned(format!("__eff_hd_{id}"));
    let op_var = syms.intern_owned(format!("__eff_hop_{id}"));
    let key_var = syms.intern_owned(format!("__eff_hkey_{id}"));
    let args_var = syms.intern_owned(format!("__eff_hargs_{id}"));
    let k_var = syms.intern_owned(format!("__eff_hk_{id}"));
    let eff_done = syms.intern("__EffDone");
    let eff_yield = syms.intern("__EffYield");
    let eff_args = syms.intern("__EffArgs");
    let busy_var = info
        .effect_thunks
        .as_ref()
        .map(|_| syms.intern_owned(format!("__eff_hbusy_{id}")));

    let done_raw = wrap_ret(CoreExpr::Var(done_var), ret);
    let done_branch = if returns_bounce {
        let mut bctx = BounceCtx {
            effect_thunks: info.effect_thunks.is_some(),
            syms,
            bounce_funcs: bounce_returning_funcs,
            handle_dispatch_funcs,
            op_ids: &info.op_ids,
            has_bounce_closures,
            closure_arities: &info.closure_arities,
            top_fns,
            keyed_layout: info.keyed_layout,
        };
        bounce_transform_expr(done_raw, &mut bctx, fresh, lifted)
    } else {
        done_raw
    };

    let captures_resumption = handlers.iter().any(|h| h.kind == HandlerKind::CaptureCont);
    let rehandle = if returns_bounce || captures_resumption {
        let rid = *fresh;
        *fresh += 1;
        let rehandle_fn = format!("__eff_rehandle_{rid}");
        let rehandle_fn_sym = syms.intern(&rehandle_fn);
        let rk_name = format!("__eff_rk_{rid}");
        let rv_name = format!("__eff_rv_{rid}");
        let rk = syms.intern(&rk_name);
        let rv = syms.intern(&rv_name);
        let mut rparams: Vec<String> = caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
        rparams.push(rk_name);
        rparams.push(rv_name);
        let mut rcall_args = cap_exprs.clone();
        rcall_args.push(CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(rk)),
            args: vec![CoreExpr::Var(rv)],
            is_tail: false,
        });
        let rbody = CoreExpr::App {
            func: handle_fn_sym,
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
            purity: Purity::PartialPure,
            body: rbody,
        });
        if returns_bounce && captures_resumption {
            bounce_returning_funcs.insert(rehandle_fn);
        }
        let mut rcaps = cap_exprs.clone();
        rcaps.push(CoreExpr::Var(k_var));
        Some(CoreExpr::Closure {
            func: rehandle_fn_sym,
            captures: rcaps,
        })
    } else {
        None
    };
    let mut yield_branch = if returns_bounce {
        CoreExpr::MakeCon {
            tag: TAG_EFF_YIELD,
            ctor_name: eff_yield,
            fields: {
                let mut fields = vec![CoreExpr::Var(op_var)];
                if info.keyed_layout {
                    fields.push(CoreExpr::Var(key_var));
                }
                fields.push(CoreExpr::Var(args_var));
                fields.push(
                    rehandle
                        .clone()
                        .expect("bounce forwarding captures the dispatcher"),
                );
                fields.extend(busy_var.map(CoreExpr::Var));
                fields
            },
        }
    } else {
        CoreExpr::IntLit(0)
    };

    for h in handlers.iter().rev() {
        let Some(&target_op_id) = info.op_ids.get(syms.resolve(h.op)) else {
            continue;
        };
        let clause = match (busy_var, &info.effect_thunks) {
            (Some(busy), Some(thunks)) => {
                let mut release = Release {
                    busy,
                    catches: thunks.catches,
                    resumes: thunks.resumptions.clone(),
                    b: Build { syms, fresh },
                };
                if has_raw_kont(h, &thunks.resumptions) {
                    // The resumption can outlive the clause.
                    let all = release.call();
                    release.b.seq(all, h.body.clone())
                } else {
                    release.clause(h.body.clone())
                }
            }
            _ => h.body.clone(),
        };
        let mut h_body = replace_resume_with_handle(
            clause,
            handle_fn_sym,
            &cap_exprs,
            k_var,
            !returns_bounce && matches!(h.body, CoreExpr::Resume(_)),
            returns_bounce.then_some((&mut *syms, &mut *fresh)),
        );
        if returns_bounce {
            let mut bctx = BounceCtx {
                effect_thunks: info.effect_thunks.is_some(),
                syms,
                bounce_funcs: bounce_returning_funcs,
                handle_dispatch_funcs,
                op_ids: &info.op_ids,
                has_bounce_closures,
                closure_arities: &info.closure_arities,
                top_fns,
                keyed_layout: info.keyed_layout,
            };
            h_body = bounce_transform_expr(h_body, &mut bctx, fresh, lifted);
            if let Some(busy) = busy_var {
                h_body = CoreExpr::App {
                    func: syms.intern("__et_finish"),
                    args: vec![h_body, CoreExpr::Var(busy)],
                    is_tail: true,
                };
            }
        }

        let mut params = h.params.as_slice();
        if h.kind == HandlerKind::CaptureCont
            && let Some((&resumption, operation_params)) = params.split_last()
        {
            params = operation_params;
            let eff_raw_ctx = syms.intern("__EffRawCtx");
            h_body = CoreExpr::Let {
                name: resumption,
                value: Box::new(CoreExpr::MakeCon {
                    tag: TAG_EFF_RAW_CTX,
                    ctor_name: eff_raw_ctx,
                    fields: vec![
                        rehandle
                            .clone()
                            .expect("raw clause captures the dispatcher"),
                        CoreExpr::Var(k_var),
                    ],
                }),
                body: Box::new(h_body),
                purity: Purity::TotalPure,
            };
        }
        let mut renamed_params = Vec::with_capacity(params.len());
        for &p in params {
            if cap_set.contains(&p) {
                let pid = *fresh;
                *fresh += 1;
                let np = syms.intern_owned(format!("{}__bh_{pid}", syms.resolve(p)));
                h_body = rename_var_in_expr(h_body, syms, p, np);
                renamed_params.push(np);
            } else {
                renamed_params.push(p);
            }
        }

        let unpacked_arm = match renamed_params.len() {
            0 => h_body,
            1 => CoreExpr::Let {
                name: renamed_params[0],
                value: Box::new(CoreExpr::Var(args_var)),
                body: Box::new(h_body),
                purity: Purity::TotalPure,
            },
            _ => CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(args_var)),
                alts: vec![CoreAlt {
                    tag: TAG_EFF_ARGS,
                    ctor_name: eff_args,
                    bindings: renamed_params,
                    body: h_body,
                }],
                default: None,
            },
        };

        let unmatched = yield_branch;
        let matched_key = if info.keyed_layout {
            let key_condition = if let Some(matcher) = &h.effect_match {
                match_runtime_key(syms, key_var, matcher)
            } else {
                CoreExpr::Prim {
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(key_var), CoreExpr::IntLit(0)],
                }
            };
            CoreExpr::If {
                cond: Box::new(key_condition),
                then_br: Box::new(unpacked_arm.clone()),
                else_br: Box::new(unmatched.clone()),
            }
        } else {
            unpacked_arm
        };
        yield_branch = CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Eq,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(op_var), CoreExpr::IntLit(target_op_id)],
            }),
            then_br: Box::new(matched_key),
            else_br: Box::new(unmatched),
        };
    }

    let handle_body = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(bounce_var)),
        alts: vec![
            CoreAlt {
                tag: TAG_EFF_DONE,
                ctor_name: eff_done,
                bindings: vec![done_var],
                body: done_branch,
            },
            CoreAlt {
                tag: TAG_EFF_YIELD,
                ctor_name: eff_yield,
                bindings: if info.keyed_layout {
                    vec![op_var, key_var, args_var, k_var]
                } else {
                    vec![op_var, args_var, k_var]
                }
                .into_iter()
                .chain(busy_var)
                .collect(),
                body: yield_branch,
            },
        ],
        default: None,
    };

    let mut params: Vec<String> = caps.iter().map(|&id| syms.resolve(id).to_owned()).collect();
    params.push(bounce_var_name);
    let mut param_types = vec![ValType::Unknown; params.len()];
    if let Some(last) = param_types.last_mut() {
        *last = ValType::HeapPtr;
    }
    lifted.push(CoreFunc {
        name: handle_fn,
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
        func: handle_fn_sym,
        args: call_args,
        is_tail: false,
    }
}

pub(super) fn replace_resume_with_handle(
    expr: CoreExpr,
    handle_fn: SymId,
    captures: &[CoreExpr],
    k_var: SymId,
    allow_tail: bool,
    mut hoist: Option<(&mut SymTable, &mut usize)>,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Resume(arg) => {
            // `bounce_transform_expr` leaves the arguments of a dispatch call as they are, so
            // an argument that may perform is evaluated before the call.
            let (arg, hoisted) = match &mut hoist {
                Some((syms, fresh)) if !is_trivial_pure_for_let(&arg) => {
                    let id = **fresh;
                    **fresh += 1;
                    let rv = syms.intern_owned(format!("__eff_ra_{id}"));
                    (CoreExpr::Var(rv), Some((rv, arg)))
                }
                _ => (*arg, None),
            };
            let mut call_args = captures.to_vec();
            call_args.push(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(k_var)),
                args: vec![arg],
                is_tail: false,
            });
            let call = CoreExpr::App {
                func: handle_fn,
                args: call_args,
                is_tail: allow_tail,
            };
            match hoisted {
                Some((name, value)) => CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(call),
                    purity: Purity::MutOrHostEffect,
                },
                None => call,
            }
        }
        other => other,
    })
}

pub(super) fn expr_calls_bounce_any(
    expr: &CoreExpr,
    syms: &SymTable,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            bounce_funcs.contains(syms.resolve(*func))
                || args
                    .iter()
                    .any(|a| expr_calls_bounce_any(a, syms, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Closure { func, captures } => {
            bounce_funcs.contains(syms.resolve(*func))
                || captures
                    .iter()
                    .any(|c| expr_calls_bounce_any(c, syms, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_calls_bounce_any(closure, syms, bounce_funcs, has_bounce_closures)
                || args
                    .iter()
                    .any(|a| expr_calls_bounce_any(a, syms, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_calls_bounce_any(value, syms, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(body, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| expr_calls_bounce_any(&b.value, syms, bounce_funcs, has_bounce_closures))
                || expr_calls_bounce_any(body, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_calls_bounce_any(e, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Throw(e) => expr_calls_bounce_any(e, syms, bounce_funcs, has_bounce_closures),
        CoreExpr::While { cond, body } => {
            expr_calls_bounce_any(cond, syms, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(body, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_calls_bounce_any(body, syms, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(handler, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| expr_calls_bounce_any(a, syms, bounce_funcs, has_bounce_closures)),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_calls_bounce_any(cond, syms, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(then_br, syms, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(else_br, syms, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_calls_bounce_any(scrutinee, syms, bounce_funcs, has_bounce_closures)
                || alts.iter().any(|a| {
                    expr_calls_bounce_any(&a.body, syms, bounce_funcs, has_bounce_closures)
                })
                || default.as_deref().is_some_and(|d| {
                    expr_calls_bounce_any(d, syms, bounce_funcs, has_bounce_closures)
                })
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_calls_bounce_any(body, syms, bounce_funcs, has_bounce_closures)
                || handlers.iter().any(|h| {
                    expr_calls_bounce_any(&h.body, syms, bounce_funcs, has_bounce_closures)
                })
                || ret.as_ref().is_some_and(|(_, r)| {
                    expr_calls_bounce_any(r, syms, bounce_funcs, has_bounce_closures)
                })
        }
        _ => false,
    }
}

fn contains_handle(expr: &CoreExpr) -> bool {
    let mut found = false;
    let _ = rewrite_bottom_up(expr.clone(), &mut |e| {
        found |= matches!(e, CoreExpr::Handle { .. });
        e
    });
    found
}

/// Gives every binder in a function its own name.
///
/// The passes below move clause bodies under the binders of the handled body, so a free
/// variable of a clause must not share its name with one of them.
pub(super) fn uniquify_binders(
    expr: CoreExpr,
    seen: &mut BTreeSet<SymId>,
    syms: &mut SymTable,
    fresh: &mut usize,
) -> CoreExpr {
    let mut pick = |name: SymId, syms: &mut SymTable| {
        if seen.insert(name) {
            return name;
        }
        let id = *fresh;
        *fresh += 1;
        let nn = syms.intern_owned(format!("{}__uq_{id}", syms.resolve(name)));
        seen.insert(nn);
        nn
    };
    let expr = match expr {
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let nn = pick(name, syms);
            CoreExpr::Let {
                name: nn,
                value,
                body: Box::new(rename_var_in_expr(*body, syms, name, nn)),
                purity,
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let nn = pick(name, syms);
            CoreExpr::LetThunk {
                name: nn,
                cycle_mode,
                value: Box::new(rename_var_in_expr(*value, syms, name, nn)),
                body: Box::new(rename_var_in_expr(*body, syms, name, nn)),
            }
        }
        CoreExpr::LetRec {
            mut bindings,
            mut body,
        } => {
            for i in 0..bindings.len() {
                let old = bindings[i].name;
                let nn = pick(old, syms);
                if nn == old {
                    continue;
                }
                bindings[i].name = nn;
                for b in &mut bindings {
                    let v = std::mem::replace(&mut b.value, CoreExpr::UnitLit);
                    b.value = rename_var_in_expr(v, syms, old, nn);
                }
                body = Box::new(rename_var_in_expr(*body, syms, old, nn));
            }
            CoreExpr::LetRec { bindings, body }
        }
        CoreExpr::Join {
            name,
            mut params,
            mut body,
            cont,
        } => {
            for p in &mut params {
                let nn = pick(*p, syms);
                body = Box::new(rename_var_in_expr(*body, syms, *p, nn));
                *p = nn;
            }
            CoreExpr::Join {
                name,
                params,
                body,
                cont,
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => CoreExpr::Case {
            scrutinee,
            alts: alts
                .into_iter()
                .map(|mut a| {
                    for b in &mut a.bindings {
                        let nn = pick(*b, syms);
                        a.body = rename_var_in_expr(a.body, syms, *b, nn);
                        *b = nn;
                    }
                    a
                })
                .collect(),
            default,
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body,
            handlers: handlers
                .into_iter()
                .map(|mut h| {
                    for p in &mut h.params {
                        let nn = pick(*p, syms);
                        h.body = rename_var_in_expr(h.body, syms, *p, nn);
                        *p = nn;
                    }
                    h
                })
                .collect(),
            ret: ret.map(|(v, r)| {
                let nn = pick(v, syms);
                (nn, Box::new(rename_var_in_expr(*r, syms, v, nn)))
            }),
        },
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let nn = pick(catch_var, syms);
            CoreExpr::TryCatch {
                body,
                catch_var: nn,
                handler: Box::new(rename_var_in_expr(*handler, syms, catch_var, nn)),
            }
        }
        other => other,
    };
    map_expr_children(expr, &mut |c| uniquify_binders(c, seen, syms, fresh))
}

/// Turns the calls of evidence closures into direct calls of `__ev_apply_<n>`.
///
/// An evidence closure returns a plain value, but `bounce_transform_expr` reads the result of
/// every closure call in a function with bounce closures as an `__EffDone` / `__EffYield` cell.
fn separate_evidence_calls(
    program: &mut CoreProgram,
    info: &EffectProgramInfo,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) {
    let mut arities = BTreeSet::new();
    let syms = &mut program.syms;
    for f in &mut program.funcs {
        if !info.has_bounce_closures(&f.name) {
            continue;
        }
        let body = std::mem::replace(&mut f.body, CoreExpr::UnitLit);
        f.body = rewrite_bottom_up(body, &mut |e| match e {
            CoreExpr::CallClosure {
                closure,
                args,
                is_tail,
            } => {
                if let CoreExpr::Var(v) = *closure
                    && syms.resolve(v).starts_with("__ev_clo_")
                {
                    arities.insert(args.len());
                    let func = syms.intern_owned(format!("__ev_apply_{}", args.len()));
                    let mut call_args = vec![CoreExpr::Var(v)];
                    call_args.extend(args);
                    return CoreExpr::App {
                        func,
                        args: call_args,
                        is_tail,
                    };
                }
                CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail,
                }
            }
            other => other,
        });
    }
    for n in arities {
        let name = format!("__ev_apply_{n}");
        let params: Vec<String> = std::iter::once("__ev_f".to_owned())
            .chain((0..n).map(|i| format!("__ev_a{i}")))
            .collect();
        let vars: Vec<SymId> = params.iter().map(|p| syms.intern(p)).collect();
        top_fns.insert(name.clone());
        lifted.push(CoreFunc {
            name,
            is_pub: false,
            param_types: vec![ValType::Unknown; params.len()],
            params,
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(vars[0])),
                args: vars[1..].iter().map(|v| CoreExpr::Var(*v)).collect(),
                is_tail: true,
            },
        });
    }
}

/// Analyzes effects until every closure that a function may call has the same representation.
///
/// A call site cannot tell whether a closure returns a plain value or an `__EffDone` /
/// `__EffYield` cell, so when one candidate is a bounce function, the others become bounce
/// functions too, through a wrapper when they are also called directly.
fn analyze_with_uniform_closures(
    program: &mut CoreProgram,
    fresh: &mut usize,
) -> EffectProgramInfo {
    let mut forced: BTreeSet<String> = BTreeSet::new();
    let mut called: BTreeSet<String> = BTreeSet::new();
    for f in &program.funcs {
        if f.is_pub {
            called.insert(f.name.clone());
        }
        collect_called_funcs(&f.body, &program.syms, &mut called);
    }
    loop {
        let info = analyze_program_effects(program, &forced);
        let mut plain = BTreeSet::new();
        for (fid, targets) in info.fn_closure_targets.iter().enumerate() {
            if info.fn_bounce_closures.contains(fid) {
                for t in targets.iter().filter(|&t| !info.bounce_funcs.contains(t)) {
                    plain.insert(info.fn_syms.resolve(SymId(t as u32)).to_owned());
                }
            }
        }
        if plain.is_empty() {
            if lift_joins_of_bounce_code(program, &info, fresh) {
                continue;
            }
            return info;
        }
        let mut renames = BTreeMap::new();
        for name in plain {
            if !called.contains(&name) {
                forced.insert(name);
                continue;
            }
            let Some(f) = program.funcs.iter().find(|f| f.name == name) else {
                continue;
            };
            let wrapper = format!("{name}__1eff_clo");
            let mut w = f.clone();
            w.name.clone_from(&wrapper);
            w.is_pub = false;
            w.body = CoreExpr::App {
                func: program.syms.intern(&name),
                args: w
                    .params
                    .iter()
                    .map(|p| CoreExpr::Var(program.syms.intern(p)))
                    .collect(),
                is_tail: false,
            };
            forced.insert(wrapper.clone());
            renames.insert(program.syms.intern(&name), program.syms.intern(&wrapper));
            program.funcs.push(w);
        }
        for f in &mut program.funcs {
            f.body = rewrite_bottom_up(
                std::mem::replace(&mut f.body, CoreExpr::UnitLit),
                &mut |e| match e {
                    CoreExpr::Closure { func, captures } => CoreExpr::Closure {
                        func: renames.get(&func).copied().unwrap_or(func),
                        captures,
                    },
                    other => other,
                },
            );
        }
        program.rebuild_func_index();
    }
}

/// Turns the join points of code that may yield into functions.
///
/// `bounce_transform_expr` moves the rest of a body into `__eff_k_*` functions, and a `Jump`
/// cannot leave a function.
fn lift_joins_of_bounce_code(
    program: &mut CoreProgram,
    info: &EffectProgramInfo,
    fresh: &mut usize,
) -> bool {
    let mut lifted = Vec::new();
    for f in &mut program.funcs {
        if !contains_nested_join(&f.body)
            || !(info.is_bounce(&f.name) || contains_general_handle(&f.body))
        {
            continue;
        }
        f.body = inline_resuming_joins(std::mem::replace(&mut f.body, CoreExpr::UnitLit));
        let mut scope: BTreeSet<SymId> = f.params.iter().map(|p| program.syms.intern(p)).collect();
        f.body = lift_joins_for_cps(
            std::mem::replace(&mut f.body, CoreExpr::UnitLit),
            &mut program.syms,
            &mut scope,
            fresh,
            &mut lifted,
            true,
        );
    }
    let any = !lifted.is_empty();
    program.funcs.extend(lifted);
    program.rebuild_func_index();
    any
}

/// Puts the body of a join point that resumes in place of its jumps, because `resume` has a
/// meaning only inside its clause.
fn inline_resuming_joins(mut expr: CoreExpr) -> CoreExpr {
    loop {
        let mut changed = false;
        expr = inline_resuming_joins_once(expr, &mut changed);
        if !changed {
            return expr;
        }
    }
}

fn inline_resuming_joins_once(expr: CoreExpr, changed: &mut bool) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } if count_resumes(&body) > 0 => {
            *changed = true;
            rewrite_bottom_up(*cont, &mut |c| match c {
                CoreExpr::Jump { name: n, args } if n == name => params
                    .iter()
                    .zip(args)
                    .rev()
                    .fold((*body).clone(), |b, (p, a)| CoreExpr::Let {
                        name: *p,
                        value: Box::new(a),
                        body: Box::new(b),
                        purity: Purity::PartialPure,
                    }),
                other => other,
            })
        }
        other => other,
    })
}

/// Like `contains_join`, but also looks inside handles, thunks, and call arguments.
fn contains_nested_join(expr: &CoreExpr) -> bool {
    let mut found = false;
    let _ = rewrite_bottom_up(expr.clone(), &mut |e| {
        found |= matches!(e, CoreExpr::Join { .. });
        e
    });
    found
}

fn contains_general_handle(expr: &CoreExpr) -> bool {
    let mut found = false;
    let _ = rewrite_bottom_up(expr.clone(), &mut |e| {
        if let CoreExpr::Handle { handlers, .. } = &e {
            found |= !handlers.iter().all(is_single_shot_tr_handler);
        }
        e
    });
    found
}

fn collect_called_funcs(expr: &CoreExpr, syms: &SymTable, out: &mut BTreeSet<String>) {
    let _ = rewrite_bottom_up(expr.clone(), &mut |e| {
        if let CoreExpr::App { func, .. } = &e {
            out.insert(syms.resolve(*func).to_owned());
        }
        e
    });
}

/// Marks the calls that leave the reach of every handle.
///
/// In a direct context (outside every handle body of a function that does not itself bounce)
/// a bounce result is unwrapped, because no operation can be pending there.
fn mark_effect_calls(
    expr: CoreExpr,
    syms: &mut SymTable,
    caught: &BTreeSet<String>,
    direct: bool,
    has_bounce_closures: bool,
    info: &EffectProgramInfo,
) -> CoreExpr {
    let unwrap = |e: CoreExpr, syms: &mut SymTable| CoreExpr::App {
        func: syms.intern("__eff_unwrap"),
        args: vec![e],
        is_tail: false,
    };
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
                    inner.insert(syms.resolve(h.op).to_owned());
                    CoreHandler {
                        op: h.op,
                        effect_match: h.effect_match.clone(),
                        params: h.params,
                        kind: h.kind,
                        body: mark_effect_calls(
                            h.body,
                            syms,
                            caught,
                            direct,
                            has_bounce_closures,
                            info,
                        ),
                    }
                })
                .collect();
            let new_body = Box::new(mark_effect_calls(
                *body,
                syms,
                &inner,
                false,
                has_bounce_closures,
                info,
            ));
            let new_ret = ret.map(|(v, b)| {
                (
                    v,
                    Box::new(mark_effect_calls(
                        *b,
                        syms,
                        caught,
                        direct,
                        has_bounce_closures,
                        info,
                    )),
                )
            });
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
            let func_name = syms.resolve(func);
            let bounce = info.is_bounce(func_name);
            if bounce
                && let Some(missing) = info.fn_syms.get(func_name).and_then(|id| {
                    info.definite_ops[id.as_usize()]
                        .iter()
                        .find(|op| !info.keyed_ops.contains(*op) && !caught.contains(*op))
                })
            {
                let missing_sym = syms.intern(missing);
                return CoreExpr::Perform {
                    eff: None,
                    op: missing_sym,
                    effect_key: None,
                    args: Vec::new(),
                };
            }
            let call = CoreExpr::App {
                func,
                args: args
                    .into_iter()
                    .map(|a| mark_effect_calls(a, syms, caught, direct, has_bounce_closures, info))
                    .collect(),
                is_tail: is_tail && !(bounce && direct),
            };
            if bounce && direct {
                unwrap(call, syms)
            } else {
                call
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } if direct && has_bounce_closures => {
            let closure =
                mark_effect_calls(*closure, syms, caught, direct, has_bounce_closures, info);
            let args = args
                .into_iter()
                .map(|a| mark_effect_calls(a, syms, caught, direct, has_bounce_closures, info))
                .collect();
            let call = call_bounce_closure(
                closure,
                args,
                is_tail && !direct,
                &info.closure_arities,
                syms,
            );
            unwrap(call, syms)
        }
        other => map_expr_children(other, &mut |child| {
            mark_effect_calls(child, syms, caught, direct, has_bounce_closures, info)
        }),
    }
}
