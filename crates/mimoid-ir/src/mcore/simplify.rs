use super::*;

pub(super) fn strip_erased_call_args(
    expr: CoreExpr,
    syms: &mut SymTable,
    erased_map: &BTreeMap<SymId, BTreeSet<usize>>,
    orig_sigs: &BTreeMap<SymId, (Vec<String>, Vec<ValType>, ValType)>,
    fresh: &mut usize,
    wrappers: &mut Vec<CoreFunc>,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if let Some(erased) = erased_map.get(&func) {
                let filtered = args
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, a)| if erased.contains(&i) { None } else { Some(a) })
                    .collect();
                CoreExpr::App {
                    func,
                    args: filtered,
                    is_tail,
                }
            } else {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(erased) = erased_map.get(&func) {
                let cap_len = captures.len();
                let filtered_captures: Vec<CoreExpr> = captures
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, c)| if erased.contains(&i) { None } else { Some(c) })
                    .collect();
                let has_uncaptured_erased = erased.iter().any(|&i| i >= cap_len);
                if has_uncaptured_erased
                    && let Some((orig_params, orig_ptypes, ret_type)) = orig_sigs.get(&func)
                {
                    let id = *fresh;
                    *fresh += 1;
                    let wrap_name = format!("__erased_clo_wrap_{}_{id}", syms.resolve(func));
                    let wrap_sym = syms.intern(&wrap_name);
                    let mut wrap_params = Vec::new();
                    let mut wrap_ptypes = Vec::new();
                    let mut call_args = Vec::new();
                    for (i, p) in orig_params.iter().enumerate() {
                        let pty = orig_ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                        if i < cap_len {
                            if !erased.contains(&i) {
                                let wp = format!("__ewc_{id}_{i}_{p}");
                                let wp_sym = syms.intern(&wp);
                                wrap_params.push(wp);
                                wrap_ptypes.push(pty);
                                call_args.push(CoreExpr::Var(wp_sym));
                            }
                        } else {
                            let wp = format!("__ewa_{id}_{i}_{p}");
                            let wp_sym = syms.intern(&wp);
                            wrap_params.push(wp);
                            wrap_ptypes.push(pty);
                            if !erased.contains(&i) {
                                call_args.push(CoreExpr::Var(wp_sym));
                            }
                        }
                    }
                    let body = CoreExpr::App {
                        func,
                        args: call_args,
                        is_tail: true,
                    };
                    let purity = infer_expr_purity(&body);
                    wrappers.push(CoreFunc {
                        name: wrap_name,
                        is_pub: false,
                        params: wrap_params,
                        param_types: wrap_ptypes,
                        ret_type: *ret_type,
                        erased_params: BTreeSet::new(),
                        unique_params: BTreeSet::new(),
                        constraints: Vec::new(),
                        assumes: Vec::new(),
                        inline_hint: InlineHint::None,
                        purity,
                        body,
                    });
                    return CoreExpr::Closure {
                        func: wrap_sym,
                        captures: filtered_captures,
                    };
                }
                CoreExpr::Closure {
                    func,
                    captures: filtered_captures,
                }
            } else {
                CoreExpr::Closure { func, captures }
            }
        }
        other => other,
    })
}

pub(super) const CASE_OF_CASE_CONT_LIMIT: usize = 64;
pub(super) const CASE_OF_CASE_SCRUT_LIMIT: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IntFact {
    gt_zero: bool,
    ge_zero: bool,
    ne_zero: bool,
    const_val: Option<i64>,
}

pub(super) struct SimplifyCtx<'a> {
    pub(super) vars: &'a mut SymTable,
    consumed_linear: BitSet,
    fresh: &'a mut usize,
    pub(super) stats: &'a mut OptimizationStats,
    pub(super) changed: bool,
    /// Variables known to hold raw integers (root ADR 0170).
    raw: RawInts,
}

impl<'a> SimplifyCtx<'a> {
    pub(super) fn new(
        vars: &'a mut SymTable,
        fresh: &'a mut usize,
        stats: &'a mut OptimizationStats,
    ) -> Self {
        Self {
            vars,
            consumed_linear: BitSet::new(),
            fresh,
            stats,
            changed: false,
            raw: RawInts::default(),
        }
    }

    pub(super) fn with_raw(self, raw: RawInts) -> Self {
        Self { raw, ..self }
    }
}

pub(super) type ClosureScopeMap = Rc<BTreeMap<SymId, (SymId, Vec<CoreExpr>)>>;
pub(super) type CtorScopeMap = Rc<BTreeMap<SymId, (u32, SymId, Vec<CoreExpr>)>>;

#[derive(Debug, Clone)]
pub(super) struct SimplifyScope<'a> {
    func_arities: &'a SymMap<usize>,
    local_vars: Rc<BitSet>,
    facts: Option<Rc<BTreeMap<SymId, IntFact>>>,
    copy_subst: Option<Rc<BTreeMap<SymId, SymId>>>,
    closures: Option<ClosureScopeMap>,
    ctors: Option<CtorScopeMap>,
    linear_scruts: Option<Rc<BTreeMap<SymId, CoreExpr>>>,
    whnf_vars: Option<Rc<BitSet>>,
}

impl<'a> SimplifyScope<'a> {
    pub(super) fn new(
        params: &[String],
        func_arities: &'a SymMap<usize>,
        vars: &mut SymTable,
    ) -> Self {
        let mut local_vars = BitSet::with_bits(params.len());
        for p in params {
            let id = vars.intern(p);
            local_vars.insert(id.as_usize());
        }
        Self {
            func_arities,
            local_vars: Rc::new(local_vars),
            facts: None,
            copy_subst: None,
            closures: None,
            ctors: None,
            linear_scruts: None,
            whnf_vars: None,
        }
    }

    #[inline]
    fn resolve_var_id(&self, id: SymId) -> SymId {
        if let Some(ref subst) = self.copy_subst
            && let Some(&target_id) = subst.get(&id)
        {
            return target_id;
        }
        id
    }

    #[inline]
    fn resolve_var_name(&self, name: &str, vars: &mut SymTable) -> SymId {
        let id = vars.intern(name);
        self.resolve_var_id(id)
    }

    #[inline]
    fn without_linear(&self) -> Self {
        Self {
            func_arities: self.func_arities,
            local_vars: Rc::clone(&self.local_vars),
            facts: self.facts.clone(),
            copy_subst: self.copy_subst.clone(),
            closures: self.closures.clone(),
            ctors: self.ctors.clone(),
            linear_scruts: None,
            whnf_vars: self.whnf_vars.clone(),
        }
    }

    fn bind_local(&mut self, id: SymId) {
        if !self.local_vars.contains(id.as_usize()) {
            Rc::make_mut(&mut self.local_vars).insert(id.as_usize());
        }
    }

    fn invalidate_var(&mut self, bound: SymId) {
        if let Some(ref rc) = self.facts
            && rc.contains_key(&bound)
        {
            let m = Rc::make_mut(self.facts.as_mut().unwrap());
            m.remove(&bound);
            if m.is_empty() {
                self.facts = None;
            }
        }
        if let Some(ref rc) = self.copy_subst
            && (rc.contains_key(&bound) || rc.values().any(|&target| target == bound))
        {
            let m = Rc::make_mut(self.copy_subst.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, &mut target| target != bound);
            if m.is_empty() {
                self.copy_subst = None;
            }
        }
        if let Some(ref rc) = self.closures
            && (rc.contains_key(&bound)
                || rc
                    .values()
                    .any(|(_, caps)| caps.iter().any(|c| occurs_in_expr(bound, c))))
        {
            let m = Rc::make_mut(self.closures.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, (_, caps)| !caps.iter().any(|c| occurs_in_expr(bound, c)));
            if m.is_empty() {
                self.closures = None;
            }
        }
        if let Some(ref rc) = self.ctors
            && (rc.contains_key(&bound)
                || rc
                    .values()
                    .any(|(_, _, fields)| fields.iter().any(|f| occurs_in_expr(bound, f))))
        {
            let m = Rc::make_mut(self.ctors.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, (_, _, fields)| !fields.iter().any(|f| occurs_in_expr(bound, f)));
            if m.is_empty() {
                self.ctors = None;
            }
        }
        if let Some(ref rc) = self.linear_scruts
            && (rc.contains_key(&bound) || rc.values().any(|expr| occurs_in_expr(bound, expr)))
        {
            let m = Rc::make_mut(self.linear_scruts.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, expr| !occurs_in_expr(bound, expr));
            if m.is_empty() {
                self.linear_scruts = None;
            }
        }
        if let Some(ref rc) = self.whnf_vars
            && rc.contains(bound.as_usize())
        {
            let bs = Rc::make_mut(self.whnf_vars.as_mut().unwrap());
            bs.remove(bound.as_usize());
            if bs.is_empty() {
                self.whnf_vars = None;
            }
        }
    }
}

pub(super) fn is_prim_whnf(op: PrimOp) -> bool {
    !matches!(op, PrimOp::RefGet | PrimOp::ArrayGet)
}

pub(super) fn is_whnf_expr(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::MakeCon { .. }
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::FloatLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. }
        | CoreExpr::Closure { .. }
        | CoreExpr::Force(_) => true,
        CoreExpr::Prim { op, .. } => is_prim_whnf(*op),
        _ => false,
    }
}

pub(super) fn is_pure_demote_whnf(expr: &CoreExpr, raw: &RawInts) -> bool {
    !matches!(expr, CoreExpr::Force(_))
        && is_whnf_expr(expr)
        && infer_expr_purity_with_raw(expr, raw) == Purity::TotalPure
}

pub(super) fn is_atomic_pure(expr: &CoreExpr) -> bool {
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

pub(super) fn contains_builtin_call(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::BuiltinCall { .. } => true,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_builtin_call(e)
        }
        CoreExpr::Throw(e) => contains_builtin_call(e),
        CoreExpr::While { cond, body } => {
            contains_builtin_call(cond) || contains_builtin_call(body)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_builtin_call(body) || contains_builtin_call(handler)
        }
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| contains_builtin_call(v)),
        CoreExpr::RecordGet { record, .. } => contains_builtin_call(record),
        CoreExpr::RecordSet { record, value, .. } => {
            contains_builtin_call(record) || contains_builtin_call(value)
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_builtin_call(value) || contains_builtin_call(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| contains_builtin_call(&b.value)) || contains_builtin_call(body)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_builtin_call(body) || contains_builtin_call(cont)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().any(contains_builtin_call),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_builtin_call(closure) || args.iter().any(contains_builtin_call)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_builtin_call(cond)
                || contains_builtin_call(then_br)
                || contains_builtin_call(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_builtin_call(scrutinee)
                || alts.iter().any(|a| contains_builtin_call(&a.body))
                || default.as_deref().is_some_and(contains_builtin_call)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            contains_builtin_call(body)
                || handlers.iter().any(|h| contains_builtin_call(&h.body))
                || ret.as_ref().is_some_and(|(_, b)| contains_builtin_call(b))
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
        | CoreExpr::MakeEffectWitness { .. } => false,
    }
}

pub(super) fn count_var_uses(target: SymId, expr: &CoreExpr, syms: &SymTable) -> usize {
    match expr {
        CoreExpr::Var(v) => usize::from(*v == target),
        CoreExpr::Let {
            name, value, body, ..
        } => {
            count_var_uses(target, value, syms)
                + if *name == target {
                    0
                } else {
                    count_var_uses(target, body, syms)
                }
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            if *name == target {
                0
            } else {
                count_var_uses(target, value, syms) + count_var_uses(target, body, syms)
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                0
            } else {
                bindings
                    .iter()
                    .map(|b| count_var_uses(target, &b.value, syms))
                    .sum::<usize>()
                    + count_var_uses(target, body, syms)
            }
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) => count_var_uses(target, e, syms),
        CoreExpr::Throw(e) => count_var_uses(target, e, syms),
        CoreExpr::While { cond, body } => {
            count_var_uses(target, cond, syms) + count_var_uses(target, body, syms)
        }
        CoreExpr::RecordMake { fields } => fields
            .iter()
            .map(|(_, v)| count_var_uses(target, v, syms))
            .sum(),
        CoreExpr::RecordGet { record, .. } => count_var_uses(target, record, syms),
        CoreExpr::RecordSet { record, value, .. } => {
            count_var_uses(target, record, syms) + count_var_uses(target, value, syms)
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let h_uses = if *catch_var == target {
                0
            } else {
                count_var_uses(target, handler, syms)
            };
            count_var_uses(target, body, syms) + h_uses
        }
        CoreExpr::Assume { pred, body } => {
            let target_name = syms.resolve(target);
            let pred_hit = match pred {
                ConstraintPred::GtZero(v)
                | ConstraintPred::GeZero(v)
                | ConstraintPred::NeZero(v) => usize::from(v == target_name),
            };
            pred_hit + count_var_uses(target, body, syms)
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let body_uses = if params.contains(&target) {
                0
            } else {
                count_var_uses(target, body, syms)
            };
            body_uses + count_var_uses(target, cont, syms)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            args.iter().map(|a| count_var_uses(target, a, syms)).sum()
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            count_var_uses(target, closure, syms)
                + args
                    .iter()
                    .map(|a| count_var_uses(target, a, syms))
                    .sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            count_var_uses(target, cond, syms)
                + count_var_uses(target, then_br, syms)
                + count_var_uses(target, else_br, syms)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let alt_uses: usize = alts
                .iter()
                .map(|a| {
                    if a.bindings.contains(&target) {
                        0
                    } else {
                        count_var_uses(target, &a.body, syms)
                    }
                })
                .sum();
            count_var_uses(target, scrutinee, syms)
                + alt_uses
                + default
                    .as_deref()
                    .map_or(0, |d| count_var_uses(target, d, syms))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let h_uses: usize = handlers
                .iter()
                .map(|h| {
                    if h.params.contains(&target) {
                        0
                    } else {
                        count_var_uses(target, &h.body, syms)
                    }
                })
                .sum();
            let r_uses = ret.as_ref().map_or(0, |(v, b)| {
                if *v == target {
                    0
                } else {
                    count_var_uses(target, b, syms)
                }
            });
            count_var_uses(target, body, syms) + h_uses + r_uses
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => 0,
    }
}

pub(super) fn extract_non_atomic_exprs(
    exprs: Vec<CoreExpr>,
    prefix: &str,
    syms: &mut SymTable,
    fresh: &mut usize,
) -> (Vec<(SymId, CoreExpr, Purity)>, Vec<CoreExpr>) {
    let mut lets = Vec::new();
    let mut atomics = Vec::with_capacity(exprs.len());
    for expr in exprs {
        if is_atomic_pure(&expr) {
            atomics.push(expr);
        } else {
            *fresh += 1;
            let name = syms.intern_owned(format!("{prefix}__s{}", *fresh));
            let purity = infer_expr_purity(&expr);
            lets.push((name, expr, purity));
            atomics.push(CoreExpr::Var(name));
        }
    }
    (lets, atomics)
}

pub(super) fn wrap_lets(lets: Vec<(SymId, CoreExpr, Purity)>, mut body: CoreExpr) -> CoreExpr {
    for (name, value, purity) in lets.into_iter().rev() {
        body = CoreExpr::Let {
            name,
            value: Box::new(value),
            body: Box::new(body),
            purity,
        };
    }
    body
}

pub(super) fn expr_produces_makecon(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::MakeCon { .. } => true,
        CoreExpr::Let { body, .. } | CoreExpr::Assume { body, .. } => expr_produces_makecon(body),
        CoreExpr::If {
            then_br, else_br, ..
        } => expr_produces_makecon(then_br) && expr_produces_makecon(else_br),
        CoreExpr::Case { alts, default, .. } => {
            !alts.is_empty()
                && alts.iter().all(|a| expr_produces_makecon(&a.body))
                && default.as_deref().is_none_or(expr_produces_makecon)
        }
        _ => false,
    }
}

pub(super) fn case_cont_node_count(alts: &[CoreAlt], default: Option<&CoreExpr>) -> usize {
    alts.iter()
        .map(|a| 1 + expr_node_count(&a.body))
        .sum::<usize>()
        + default.map_or(0, expr_node_count)
}

pub(super) fn collect_case_cont_free_vars(
    alts: &[CoreAlt],
    default: Option<&CoreExpr>,
) -> BTreeSet<SymId> {
    let mut fv = BTreeSet::new();
    for alt in alts {
        let mut afv = BTreeSet::new();
        collect_free_vars(&alt.body, &mut afv);
        for b in &alt.bindings {
            afv.remove(b);
        }
        fv.extend(afv);
    }
    if let Some(d) = default {
        collect_free_vars(d, &mut fv);
    }
    fv
}

pub(super) fn rename_single_var(
    expr: CoreExpr,
    syms: &mut SymTable,
    old: SymId,
    new_name: SymId,
    fresh: &mut usize,
) -> CoreExpr {
    let mut renames = BTreeMap::new();
    renames.insert(old, new_name);
    rename_bound_vars(expr, syms, &mut renames, fresh)
}

pub(super) fn simplify_call_closure(
    closure: CoreExpr,
    args: Vec<CoreExpr>,
    is_tail: bool,
    scope: &SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    if let CoreExpr::Let {
        name,
        value,
        body,
        purity,
    } = closure
    {
        let (name, body) = if args.iter().any(|a| occurs_in_expr(name, a)) {
            *ctx.fresh += 1;
            let nn = ctx
                .vars
                .intern_owned(format!("{}__s{}", ctx.vars.resolve(name), *ctx.fresh));
            let renamed = rename_single_var(*body, ctx.vars, name, nn, ctx.fresh);
            (nn, renamed)
        } else {
            (name, *body)
        };
        let mut inner_scope = scope.without_linear();
        inner_scope.invalidate_var(name);
        inner_scope.bind_local(name);
        ctx.changed = true;
        return CoreExpr::Let {
            name,
            value,
            body: Box::new(simplify_call_closure(
                body,
                args,
                is_tail,
                &inner_scope,
                ctx,
            )),
            purity,
        };
    }

    let resolved = match &closure {
        CoreExpr::Closure { func, captures } => Some((*func, captures.clone())),
        CoreExpr::Var(v) => {
            let from_scope = scope.closures.as_ref().and_then(|m| m.get(v)).cloned();
            from_scope.or_else(|| {
                let is_local = scope.local_vars.contains(v.as_usize());
                if !is_local
                    && scope
                        .func_arities
                        .get(ctx.vars.resolve(*v))
                        .is_some_and(|&a| a > 0)
                {
                    Some((*v, Vec::new()))
                } else {
                    None
                }
            })
        }
        _ => None,
    };

    if let Some((func, captures)) = resolved
        && let Some(&arity) = scope.func_arities.get(ctx.vars.resolve(func))
    {
        let total = captures.len() + args.len();
        if total == arity {
            ctx.changed = true;
            let mut all_args = captures;
            all_args.extend(args);
            return CoreExpr::App {
                func,
                args: all_args,
                is_tail,
            };
        }
        if total < arity {
            ctx.changed = true;
            let mut all_caps = captures;
            all_caps.extend(args);
            let (pre_lets, atomic_caps) =
                extract_non_atomic_exprs(all_caps, "cap", ctx.vars, ctx.fresh);
            return wrap_lets(
                pre_lets,
                CoreExpr::Closure {
                    func,
                    captures: atomic_caps,
                },
            );
        }
        if arity > captures.len() {
            ctx.changed = true;
            let split = arity - captures.len();
            let mut iter = args.into_iter();
            let mut first_args = captures;
            first_args.extend(iter.by_ref().take(split));
            let rest_args: Vec<CoreExpr> = iter.collect();
            return CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::App {
                    func,
                    args: first_args,
                    is_tail: false,
                }),
                args: rest_args,
                is_tail,
            };
        }
    }

    CoreExpr::CallClosure {
        closure: Box::new(closure),
        args,
        is_tail,
    }
}

pub(super) fn fold_case_with_ctor(
    tag: u32,
    fields: Vec<CoreExpr>,
    alts: Vec<CoreAlt>,
    default: Option<Box<CoreExpr>>,
    scope: &mut SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> Option<CoreExpr> {
    if let Some(alt) = alts
        .into_iter()
        .find(|a| a.tag == tag && a.bindings.len() == fields.len())
    {
        ctx.changed = true;
        ctx.stats.branches_eliminated += 1;
        let binding_set: BTreeSet<SymId> = alt.bindings.iter().copied().collect();
        let needs_temps = fields.iter().enumerate().any(|(i, f)| {
            alt.bindings[..i].iter().any(|&b| occurs_in_expr(b, f))
                || binding_set
                    .iter()
                    .any(|&b| b != alt.bindings[i] && occurs_in_expr(b, f))
        });

        let mut expr = alt.body;
        if needs_temps {
            let mut temps = Vec::with_capacity(fields.len());
            for (b, f) in alt.bindings.into_iter().zip(fields) {
                *ctx.fresh += 1;
                let t = ctx
                    .vars
                    .intern_owned(format!("{}__s{}", ctx.vars.resolve(b), *ctx.fresh));
                temps.push((t, b, f));
            }
            for &(_, b, _) in temps.iter().rev() {
                let t = temps
                    .iter()
                    .find(|&&(_, bb, _)| bb == b)
                    .expect("temp exists")
                    .0;
                expr = CoreExpr::Let {
                    name: b,
                    value: Box::new(CoreExpr::Var(t)),
                    body: Box::new(expr),
                    purity: Purity::TotalPure,
                };
            }
            for (t, _, f) in temps.into_iter().rev() {
                let purity = infer_expr_purity(&f);
                expr = CoreExpr::Let {
                    name: t,
                    value: Box::new(f),
                    body: Box::new(expr),
                    purity,
                };
            }
        } else {
            for (b, f) in alt.bindings.into_iter().zip(fields).rev() {
                let purity = infer_expr_purity(&f);
                expr = CoreExpr::Let {
                    name: b,
                    value: Box::new(f),
                    body: Box::new(expr),
                    purity,
                };
            }
        }
        return Some(simplify_core(expr, scope, ctx));
    }

    if let Some(def) = default {
        ctx.changed = true;
        ctx.stats.branches_eliminated += 1;
        return Some(simplify_core(*def, scope, ctx));
    }

    None
}

pub(super) fn simplify_case(
    scrutinee: CoreExpr,
    alts: Vec<CoreAlt>,
    default: Option<Box<CoreExpr>>,
    scope: &mut SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    let s_scrut = if let CoreExpr::Var(v) = scrutinee {
        let resolved = scope.resolve_var_id(v);
        if resolved != v {
            ctx.changed = true;
        }
        let lin_match = if let Some(ref mut lin) = scope.linear_scruts
            && lin.contains_key(&resolved)
        {
            let m = Rc::make_mut(lin);
            let lin_val = m.remove(&resolved).expect("checked");
            if m.is_empty() {
                scope.linear_scruts = None;
            }
            ctx.consumed_linear.insert(resolved.as_usize());
            ctx.changed = true;
            Some(lin_val)
        } else {
            None
        };
        lin_match.unwrap_or(CoreExpr::Var(resolved))
    } else {
        let mut scrut_scope = scope.without_linear();
        simplify_core(scrutinee, &mut scrut_scope, ctx)
    };

    match s_scrut {
        CoreExpr::MakeCon {
            tag, ref fields, ..
        } => {
            let mut branch_scope = scope.without_linear();
            if let Some(folded) = fold_case_with_ctor(
                tag,
                fields.clone(),
                alts.clone(),
                default.clone(),
                &mut branch_scope,
                ctx,
            ) {
                return folded;
            }
        }
        CoreExpr::Var(v) if scope.ctors.as_ref().is_some_and(|m| m.contains_key(&v)) => {
            let (tag, _, fields) = scope.ctors.as_ref().expect("checked")[&v].clone();
            let mut branch_scope = scope.without_linear();
            if let Some(folded) = fold_case_with_ctor(
                tag,
                fields,
                alts.clone(),
                default.clone(),
                &mut branch_scope,
                ctx,
            ) {
                return folded;
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let cont_fv = collect_case_cont_free_vars(&alts, default.as_deref());
            let (name, body) = if cont_fv.contains(&name) {
                *ctx.fresh += 1;
                let nn =
                    ctx.vars
                        .intern_owned(format!("{}__s{}", ctx.vars.resolve(name), *ctx.fresh));
                let renamed = rename_single_var(*body, ctx.vars, name, nn, ctx.fresh);
                (nn, renamed)
            } else {
                (name, *body)
            };
            let lifted = CoreExpr::Let {
                name,
                value,
                body: Box::new(CoreExpr::Case {
                    scrutinee: Box::new(body),
                    alts,
                    default,
                }),
                purity,
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(lifted, &mut next_scope, ctx);
        }
        CoreExpr::Assume { pred, body } => {
            let lifted = CoreExpr::Assume {
                pred,
                body: Box::new(CoreExpr::Case {
                    scrutinee: body,
                    alts,
                    default,
                }),
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(lifted, &mut next_scope, ctx);
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } if case_cont_node_count(&alts, default.as_deref()) <= CASE_OF_CASE_CONT_LIMIT
            && 1 + expr_node_count(&cond)
                + expr_node_count(&then_br)
                + expr_node_count(&else_br)
                <= CASE_OF_CASE_SCRUT_LIMIT
            && expr_produces_makecon(&then_br)
            && expr_produces_makecon(&else_br) =>
        {
            let pushed = CoreExpr::If {
                cond,
                then_br: Box::new(CoreExpr::Case {
                    scrutinee: then_br,
                    alts: alts.clone(),
                    default: default.clone(),
                }),
                else_br: Box::new(CoreExpr::Case {
                    scrutinee: else_br,
                    alts,
                    default,
                }),
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(pushed, &mut next_scope, ctx);
        }
        CoreExpr::Case {
            scrutinee: inner_scrut,
            alts: inner_alts,
            default: inner_def,
        } if !inner_alts.is_empty()
            && case_cont_node_count(&alts, default.as_deref()) <= CASE_OF_CASE_CONT_LIMIT
            && expr_node_count(&inner_scrut)
                + case_cont_node_count(&inner_alts, inner_def.as_deref())
                <= CASE_OF_CASE_SCRUT_LIMIT
            && inner_alts.iter().all(|a| expr_produces_makecon(&a.body))
            && inner_def.as_deref().is_none_or(expr_produces_makecon) =>
        {
            let cont_fv = collect_case_cont_free_vars(&alts, default.as_deref());
            let new_inner_alts = inner_alts
                .into_iter()
                .map(|ia| {
                    let mut renames = BTreeMap::new();
                    let mut new_bindings = Vec::with_capacity(ia.bindings.len());
                    for b in ia.bindings {
                        if cont_fv.contains(&b) {
                            *ctx.fresh += 1;
                            let nb = ctx.vars.intern_owned(format!(
                                "{}__s{}",
                                ctx.vars.resolve(b),
                                *ctx.fresh
                            ));
                            renames.insert(b, nb);
                            new_bindings.push(nb);
                        } else {
                            new_bindings.push(b);
                        }
                    }
                    let ibody = if renames.is_empty() {
                        ia.body
                    } else {
                        rename_bound_vars(ia.body, ctx.vars, &mut renames, ctx.fresh)
                    };
                    CoreAlt {
                        tag: ia.tag,
                        ctor_name: ia.ctor_name,
                        bindings: new_bindings,
                        body: CoreExpr::Case {
                            scrutinee: Box::new(ibody),
                            alts: alts.clone(),
                            default: default.clone(),
                        },
                    }
                })
                .collect();
            let new_inner_def = inner_def.map(|d| {
                Box::new(CoreExpr::Case {
                    scrutinee: d,
                    alts,
                    default,
                })
            });
            let pushed = CoreExpr::Case {
                scrutinee: inner_scrut,
                alts: new_inner_alts,
                default: new_inner_def,
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(pushed, &mut next_scope, ctx);
        }
        _ => {}
    }

    simplify_case_branches(s_scrut, alts, default, scope, ctx)
}

pub(super) fn simplify_case_branches(
    scrutinee: CoreExpr,
    alts: Vec<CoreAlt>,
    default: Option<Box<CoreExpr>>,
    scope: &SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    let new_alts = alts
        .into_iter()
        .map(|alt| {
            let mut alt_scope = scope.without_linear();
            for &b in &alt.bindings {
                alt_scope.invalidate_var(b);
                alt_scope.bind_local(b);
            }
            CoreAlt {
                tag: alt.tag,
                ctor_name: alt.ctor_name,
                bindings: alt.bindings,
                body: simplify_core(alt.body, &mut alt_scope, ctx),
            }
        })
        .collect();
    let new_def = default.map(|d| {
        let mut def_scope = scope.without_linear();
        Box::new(simplify_core(*d, &mut def_scope, ctx))
    });
    CoreExpr::Case {
        scrutinee: Box::new(scrutinee),
        alts: new_alts,
        default: new_def,
    }
}

pub(super) fn simplify_core(
    expr: CoreExpr,
    scope: &mut SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    match expr {
        CoreExpr::Var(v) => {
            if let Some(ref subst) = scope.copy_subst
                && let Some(&target_id) = subst.get(&v)
            {
                if target_id != v {
                    ctx.changed = true;
                }
                return CoreExpr::Var(target_id);
            }
            CoreExpr::Var(v)
        }
        CoreExpr::Assume { pred, body } => {
            ctx.changed = true;
            match &pred {
                ConstraintPred::GtZero(v) => {
                    let rv_id = scope.resolve_var_name(v, ctx.vars);
                    let facts = Rc::make_mut(scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        rv_id,
                        IntFact {
                            gt_zero: true,
                            ge_zero: true,
                            ne_zero: true,
                            const_val: None,
                        },
                    );
                }
                ConstraintPred::GeZero(v) => {
                    let rv_id = scope.resolve_var_name(v, ctx.vars);
                    let facts = Rc::make_mut(scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        rv_id,
                        IntFact {
                            gt_zero: false,
                            ge_zero: true,
                            ne_zero: false,
                            const_val: None,
                        },
                    );
                }
                ConstraintPred::NeZero(v) => {
                    let rv_id = scope.resolve_var_name(v, ctx.vars);
                    let facts = Rc::make_mut(scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        rv_id,
                        IntFact {
                            gt_zero: false,
                            ge_zero: false,
                            ne_zero: true,
                            const_val: None,
                        },
                    );
                }
            }
            simplify_core(*body, scope, ctx)
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let mut val_scope = scope.without_linear();
            let val = simplify_core(*value, &mut val_scope, ctx);

            let (pre_lets, val) = match val {
                CoreExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } => {
                    let (lets, atomics) =
                        extract_non_atomic_exprs(fields, "fld", ctx.vars, ctx.fresh);
                    if !lets.is_empty() {
                        ctx.changed = true;
                    }
                    (
                        lets,
                        CoreExpr::MakeCon {
                            tag,
                            ctor_name,
                            fields: atomics,
                        },
                    )
                }
                CoreExpr::Closure { func, captures } => {
                    let (lets, atomics) =
                        extract_non_atomic_exprs(captures, "cap", ctx.vars, ctx.fresh);
                    if !lets.is_empty() {
                        ctx.changed = true;
                    }
                    (
                        lets,
                        CoreExpr::Closure {
                            func,
                            captures: atomics,
                        },
                    )
                }
                other => (Vec::new(), other),
            };

            let mut body_scope = if pre_lets.is_empty()
                && infer_expr_purity_with_raw(&val, &ctx.raw) == Purity::TotalPure
                && !contains_builtin_call(&val)
            {
                let mut s = scope.clone();
                if let Some(ref lin) = s.linear_scruts {
                    let any_drop = lin.iter().any(|(&k_id, expr)| {
                        occurs_in_expr(k_id, &val) || occurs_in_expr(name, expr)
                    });
                    if any_drop {
                        let m = Rc::make_mut(s.linear_scruts.as_mut().unwrap());
                        m.retain(|&k_id, expr| {
                            !occurs_in_expr(k_id, &val) && !occurs_in_expr(name, expr)
                        });
                        if m.is_empty() {
                            s.linear_scruts = None;
                        }
                    }
                }
                s
            } else {
                scope.without_linear()
            };

            let copy_target = if let CoreExpr::Var(src) = val {
                let resolved = scope.resolve_var_id(src);
                if scope.local_vars.contains(resolved.as_usize()) && resolved != name {
                    Some(resolved)
                } else {
                    None
                }
            } else {
                None
            };
            let fn_target = if let CoreExpr::Var(src) = val {
                let is_local = scope.local_vars.contains(src.as_usize());
                if !is_local
                    && scope
                        .func_arities
                        .get(ctx.vars.resolve(src))
                        .is_some_and(|&a| a > 0)
                {
                    Some(src)
                } else {
                    None
                }
            } else {
                None
            };

            body_scope.invalidate_var(name);
            body_scope.bind_local(name);

            let val_is_whnf = is_whnf_expr(&val)
                || copy_target.is_some_and(|tid| {
                    scope
                        .whnf_vars
                        .as_ref()
                        .is_some_and(|bs| bs.contains(tid.as_usize()))
                });
            if val_is_whnf {
                Rc::make_mut(body_scope.whnf_vars.get_or_insert_with(Default::default))
                    .insert(name.as_usize());
            }

            match &val {
                CoreExpr::IntLit(c) => {
                    let facts = Rc::make_mut(body_scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        name,
                        IntFact {
                            gt_zero: *c > 0,
                            ge_zero: *c >= 0,
                            ne_zero: *c != 0,
                            const_val: Some(*c),
                        },
                    );
                }
                CoreExpr::Closure { func, captures } => {
                    let closures =
                        Rc::make_mut(body_scope.closures.get_or_insert_with(Default::default));
                    closures.insert(name, (*func, captures.clone()));
                }
                CoreExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } => {
                    let ctors = Rc::make_mut(body_scope.ctors.get_or_insert_with(Default::default));
                    ctors.insert(name, (*tag, *ctor_name, fields.clone()));
                }
                _ => {
                    if let Some(target_id) = copy_target {
                        let subst = Rc::make_mut(
                            body_scope.copy_subst.get_or_insert_with(Default::default),
                        );
                        subst.insert(name, target_id);
                    } else if let Some(func) = fn_target {
                        let closures =
                            Rc::make_mut(body_scope.closures.get_or_insert_with(Default::default));
                        closures.insert(name, (func, Vec::new()));
                    } else if pre_lets.is_empty()
                        && expr_produces_makecon(&val)
                        && expr_node_count(&val) <= CASE_OF_CASE_SCRUT_LIMIT
                        && count_var_uses(name, &body, ctx.vars) == 1
                    {
                        let lin = Rc::make_mut(
                            body_scope
                                .linear_scruts
                                .get_or_insert_with(Default::default),
                        );
                        lin.insert(name, val.clone());
                    }
                }
            }

            let body = simplify_core(*body, &mut body_scope, ctx);
            if ctx.consumed_linear.remove(name.as_usize()) {
                ctx.changed = true;
                return wrap_lets(pre_lets, body);
            }
            let declared_p = if purity == Purity::MutOrHostEffect
                || (purity == Purity::PartialPure && matches!(val, CoreExpr::Force(_)))
                || contains_builtin_call(&val)
            {
                purity
            } else {
                Purity::TotalPure
            };
            let eff_purity = declared_p.max(infer_expr_purity_with_raw(&val, &ctx.raw));
            // An exact operation may be dropped with its unused value (root ADR 0170).
            let drop_purity =
                declared_p.max(infer_expr_purity_with_raw(&val, &RawInts::everything()));
            if drop_purity == Purity::TotalPure && !occurs_in_expr(name, &body) {
                ctx.changed = true;
                return wrap_lets(pre_lets, body);
            }
            if eff_purity != purity {
                ctx.changed = true;
            }
            wrap_lets(
                pre_lets,
                CoreExpr::Let {
                    name,
                    value: Box::new(val),
                    body: Box::new(body),
                    purity: eff_purity,
                },
            )
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let mut inner_scope = scope.without_linear();
            inner_scope.invalidate_var(name);
            inner_scope.bind_local(name);
            let val = simplify_core(*value, &mut inner_scope, ctx);
            let body = simplify_core(*body, &mut inner_scope, ctx);
            if infer_expr_purity(&val) <= Purity::PartialPure && !occurs_in_expr(name, &body) {
                ctx.changed = true;
                return body;
            }
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: Box::new(val),
                body: Box::new(body),
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inner_scope = scope.without_linear();
            for b in &bindings {
                inner_scope.invalidate_var(b.name);
                inner_scope.bind_local(b.name);
            }
            let new_bindings: Vec<CoreRecBinding> = bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: simplify_core(b.value, &mut inner_scope, ctx),
                })
                .collect();
            let sbody = simplify_core(*body, &mut inner_scope, ctx);

            // Dead LetRec binding elimination via reachability from body and impure roots.
            let mut name_to_idx: BTreeMap<SymId, usize> = BTreeMap::new();
            for (i, b) in new_bindings.iter().enumerate() {
                name_to_idx.insert(b.name, i);
            }
            let mut reachable = vec![false; new_bindings.len()];
            let mut worklist: Vec<usize> = Vec::new();
            let mut body_fv = BTreeSet::new();
            collect_free_vars(&sbody, &mut body_fv);
            for v in &body_fv {
                if let Some(&idx) = name_to_idx.get(v)
                    && !reachable[idx]
                {
                    reachable[idx] = true;
                    worklist.push(idx);
                }
            }
            for (i, b) in new_bindings.iter().enumerate() {
                if infer_expr_purity(&b.value) > Purity::PartialPure && !reachable[i] {
                    reachable[i] = true;
                    worklist.push(i);
                }
            }
            while let Some(idx) = worklist.pop() {
                let mut bfv = BTreeSet::new();
                collect_free_vars(&new_bindings[idx].value, &mut bfv);
                for v in &bfv {
                    if let Some(&dep) = name_to_idx.get(v)
                        && !reachable[dep]
                    {
                        reachable[dep] = true;
                        worklist.push(dep);
                    }
                }
            }
            let mut kept: Vec<CoreRecBinding> = new_bindings
                .into_iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    if reachable[i] {
                        Some(b)
                    } else {
                        ctx.changed = true;
                        None
                    }
                })
                .collect();
            if kept.is_empty() {
                ctx.changed = true;
                return sbody;
            }
            if kept.len() == 1 && !occurs_in_expr(kept[0].name, &kept[0].value) {
                let b = kept.pop().expect("len == 1");
                ctx.changed = true;
                if is_pure_demote_whnf(&b.value, &ctx.raw) {
                    return CoreExpr::Let {
                        name: b.name,
                        value: Box::new(b.value),
                        body: Box::new(sbody),
                        purity: Purity::TotalPure,
                    };
                }
                return CoreExpr::LetThunk {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: Box::new(b.value),
                    body: Box::new(sbody),
                };
            }
            CoreExpr::LetRec {
                bindings: kept,
                body: Box::new(sbody),
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut body_scope = scope.without_linear();
            for &p in &params {
                body_scope.invalidate_var(p);
                body_scope.bind_local(p);
            }
            let sbody = simplify_core(*body, &mut body_scope, ctx);
            let mut cont_scope = scope.without_linear();
            let scont = simplify_core(*cont, &mut cont_scope, ctx);
            CoreExpr::Join {
                name,
                params,
                body: Box::new(sbody),
                cont: Box::new(scont),
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut body_scope = scope.without_linear();
            let sbody = simplify_core(*body, &mut body_scope, ctx);
            let shandlers = handlers
                .into_iter()
                .map(|h| {
                    let mut h_scope = scope.without_linear();
                    for &p in &h.params {
                        h_scope.invalidate_var(p);
                        h_scope.bind_local(p);
                    }
                    CoreHandler {
                        op: h.op,
                        effect_match: h.effect_match.clone(),
                        params: h.params,
                        kind: h.kind,
                        body: simplify_core(h.body, &mut h_scope, ctx),
                    }
                })
                .collect();
            let sret = ret.map(|(v, b)| {
                let mut r_scope = scope.without_linear();
                r_scope.invalidate_var(v);
                r_scope.bind_local(v);
                (v, Box::new(simplify_core(*b, &mut r_scope, ctx)))
            });
            CoreExpr::Handle {
                body: Box::new(sbody),
                handlers: shandlers,
                ret: sret,
            }
        }
        CoreExpr::Prim { op, kind, args } => {
            let mut arg_scope = scope.without_linear();
            let sargs: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| simplify_core(a, &mut arg_scope, ctx))
                .collect();
            // An exact operation on known 64-bit integers has the wrong mark: the lowering to mSSA
            // reports it, so it must not be folded away here.
            let on_words = kind != IntKind::Exact;
            if on_words
                && op == PrimOp::Gt
                && sargs.len() == 2
                && let (CoreExpr::Var(vid), CoreExpr::IntLit(0)) = (&sargs[0], &sargs[1])
                && let Some(ref facts) = scope.facts
                && facts.get(vid).is_some_and(|f| f.gt_zero)
            {
                ctx.changed = true;
                return CoreExpr::BoolLit(true);
            }
            if on_words
                && op == PrimOp::Ge
                && sargs.len() == 2
                && let (CoreExpr::Var(vid), CoreExpr::IntLit(0)) = (&sargs[0], &sargs[1])
                && let Some(ref facts) = scope.facts
                && facts.get(vid).is_some_and(|f| f.ge_zero)
            {
                ctx.changed = true;
                return CoreExpr::BoolLit(true);
            }
            if on_words
                && sargs.len() == 2
                && let (CoreExpr::IntLit(l), CoreExpr::IntLit(r)) = (&sargs[0], &sargs[1])
            {
                let folded = match op {
                    PrimOp::Add => Some(CoreExpr::IntLit(l.wrapping_add(*r))),
                    PrimOp::Sub => Some(CoreExpr::IntLit(l.wrapping_sub(*r))),
                    PrimOp::Mul => Some(CoreExpr::IntLit(l.wrapping_mul(*r))),
                    PrimOp::Eq => Some(CoreExpr::BoolLit(l == r)),
                    PrimOp::Ne => Some(CoreExpr::BoolLit(l != r)),
                    PrimOp::Lt => Some(CoreExpr::BoolLit(l < r)),
                    PrimOp::Le => Some(CoreExpr::BoolLit(l <= r)),
                    PrimOp::Gt => Some(CoreExpr::BoolLit(l > r)),
                    PrimOp::Ge => Some(CoreExpr::BoolLit(l >= r)),
                    PrimOp::BitAnd => Some(CoreExpr::IntLit(l & r)),
                    PrimOp::BitOr => Some(CoreExpr::IntLit(l | r)),
                    PrimOp::BitXor => Some(CoreExpr::IntLit(l ^ r)),
                    PrimOp::Shl => Some(CoreExpr::IntLit(l.wrapping_shl((*r & 63) as u32))),
                    PrimOp::AShr => Some(CoreExpr::IntLit(l.wrapping_shr((*r & 63) as u32))),
                    PrimOp::LShr => Some(CoreExpr::IntLit(
                        ((*l as u64).wrapping_shr((*r & 63) as u32)) as i64,
                    )),
                    PrimOp::ULt => Some(CoreExpr::BoolLit((*l as u64) < (*r as u64))),
                    PrimOp::ULe => Some(CoreExpr::BoolLit((*l as u64) <= (*r as u64))),
                    PrimOp::UGt => Some(CoreExpr::BoolLit((*l as u64) > (*r as u64))),
                    PrimOp::UGe => Some(CoreExpr::BoolLit((*l as u64) >= (*r as u64))),
                    _ => None,
                };
                if let Some(res) = folded {
                    ctx.changed = true;
                    return res;
                }
            }
            CoreExpr::Prim {
                op,
                kind,
                args: sargs,
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let mut cond_scope = scope.without_linear();
            let scond = simplify_core(*cond, &mut cond_scope, ctx);
            match scond {
                CoreExpr::BoolLit(true) => {
                    ctx.changed = true;
                    ctx.stats.branches_eliminated += 1;
                    let mut then_scope = scope.without_linear();
                    simplify_core(*then_br, &mut then_scope, ctx)
                }
                CoreExpr::BoolLit(false) => {
                    ctx.changed = true;
                    ctx.stats.branches_eliminated += 1;
                    let mut else_scope = scope.without_linear();
                    simplify_core(*else_br, &mut else_scope, ctx)
                }
                other => {
                    let mut then_scope = scope.without_linear();
                    let mut else_scope = scope.without_linear();
                    CoreExpr::If {
                        cond: Box::new(other),
                        then_br: Box::new(simplify_core(*then_br, &mut then_scope, ctx)),
                        else_br: Box::new(simplify_core(*else_br, &mut else_scope, ctx)),
                    }
                }
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            let mut sub_scope = scope.without_linear();
            let s_closure = simplify_core(*closure, &mut sub_scope, ctx);
            let s_args = args
                .into_iter()
                .map(|a| simplify_core(a, &mut sub_scope, ctx))
                .collect();
            simplify_call_closure(s_closure, s_args, is_tail, scope, ctx)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => simplify_case(*scrutinee, alts, default, scope, ctx),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let mut body_scope = scope.without_linear();
            let sbody = simplify_core(*body, &mut body_scope, ctx);
            let mut h_scope = scope.without_linear();
            h_scope.invalidate_var(catch_var);
            h_scope.bind_local(catch_var);
            let shandler = simplify_core(*handler, &mut h_scope, ctx);
            CoreExpr::TryCatch {
                body: Box::new(sbody),
                catch_var,
                handler: Box::new(shandler),
            }
        }
        CoreExpr::Force(e) => {
            let mut sub_scope = scope.without_linear();
            let inner = simplify_core(*e, &mut sub_scope, ctx);
            if let CoreExpr::LetThunk {
                name, value, body, ..
            } = &inner
                && matches!(body.as_ref(), CoreExpr::Var(v) if *v == *name)
            {
                let mut fv = BTreeSet::new();
                collect_free_vars(value, &mut fv);
                if !fv.contains(name)
                    && let CoreExpr::LetThunk { value, .. } = inner
                {
                    ctx.changed = true;
                    return CoreExpr::Force(value);
                }
            }
            match &inner {
                CoreExpr::Force(_)
                | CoreExpr::MakeCon { .. }
                | CoreExpr::IntLit(_)
                | CoreExpr::BoolLit(_)
                | CoreExpr::FloatLit(_)
                | CoreExpr::StrLit(_)
                | CoreExpr::BigIntLit { .. }
                | CoreExpr::HostOpaqueLit { .. }
                | CoreExpr::UnitLit
                | CoreExpr::Erased
                | CoreExpr::MakeEffectWitness { .. }
                | CoreExpr::Closure { .. } => {
                    ctx.changed = true;
                    inner
                }
                CoreExpr::Prim { op, .. } if is_prim_whnf(*op) => {
                    ctx.changed = true;
                    inner
                }
                CoreExpr::Var(v) => {
                    let resolved = scope.resolve_var_id(*v);
                    let is_known_val = scope
                        .ctors
                        .as_ref()
                        .is_some_and(|m| m.contains_key(&resolved))
                        || scope
                            .closures
                            .as_ref()
                            .is_some_and(|m| m.contains_key(&resolved))
                        || scope
                            .whnf_vars
                            .as_ref()
                            .is_some_and(|bs| bs.contains(resolved.as_usize()));
                    if is_known_val {
                        ctx.changed = true;
                        CoreExpr::Var(resolved)
                    } else {
                        CoreExpr::Force(Box::new(inner))
                    }
                }
                _ => CoreExpr::Force(Box::new(inner)),
            }
        }
        other => {
            let mut sub_scope = scope.without_linear();
            map_expr_children(other, &mut |child| {
                simplify_core(child, &mut sub_scope, ctx)
            })
        }
    }
}

pub(super) fn erase_unused_dependent_params(
    func: &mut CoreFunc,
    syms: &SymTable,
    stats: &mut OptimizationStats,
) {
    if func.assumes.is_empty() {
        return;
    }
    let mut fv = BTreeSet::new();
    collect_free_vars(&func.body, &mut fv);
    for (idx, p) in func.params.iter().enumerate() {
        let is_used = syms.get(p).is_some_and(|pid| fv.contains(&pid));
        if !is_used
            && func.assumes.iter().any(|a| match a {
                ConstraintPred::GtZero(v)
                | ConstraintPred::GeZero(v)
                | ConstraintPred::NeZero(v) => v == p,
            })
            && func.erased_params.insert(idx)
        {
            stats.erased_dependent_args += 1;
        }
    }
}

pub(crate) fn map_expr_children<F>(expr: CoreExpr, f: &mut F) -> CoreExpr
where
    F: FnMut(CoreExpr) -> CoreExpr,
{
    match expr {
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => CoreExpr::Let {
            name,
            value: Box::new(f(*value)),
            body: Box::new(f(*body)),
            purity,
        },
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => CoreExpr::LetThunk {
            name,
            cycle_mode,
            value: Box::new(f(*value)),
            body: Box::new(f(*body)),
        },
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings: bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: f(b.value),
                })
                .collect(),
            body: Box::new(f(*body)),
        },
        CoreExpr::Force(e) => CoreExpr::Force(Box::new(f(*e))),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => CoreExpr::Join {
            name,
            params,
            body: Box::new(f(*body)),
            cont: Box::new(f(*cont)),
        },
        CoreExpr::Jump { name, args } => CoreExpr::Jump {
            name,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Prim { op, kind, args } => CoreExpr::Prim {
            op,
            kind,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields: fields.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => CoreExpr::Case {
            scrutinee: Box::new(f(*scrutinee)),
            alts: alts
                .into_iter()
                .map(|a| CoreAlt {
                    tag: a.tag,
                    ctor_name: a.ctor_name,
                    bindings: a.bindings,
                    body: f(a.body),
                })
                .collect(),
            default: default.map(|d| Box::new(f(*d))),
        },
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => CoreExpr::If {
            cond: Box::new(f(*cond)),
            then_br: Box::new(f(*then_br)),
            else_br: Box::new(f(*else_br)),
        },
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => CoreExpr::App {
            func,
            args: args.into_iter().map(&mut *f).collect(),
            is_tail,
        },
        CoreExpr::BuiltinCall { name, args } => CoreExpr::BuiltinCall {
            name,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Closure { func, captures } => CoreExpr::Closure {
            func,
            captures: captures.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => CoreExpr::CallClosure {
            closure: Box::new(f(*closure)),
            args: args.into_iter().map(&mut *f).collect(),
            is_tail,
        },
        CoreExpr::HostCall { eff, op, args } => CoreExpr::HostCall {
            eff,
            op,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body: Box::new(f(*body)),
            handlers: handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    effect_match: h.effect_match.clone(),
                    params: h.params,
                    kind: h.kind,
                    body: f(h.body),
                })
                .collect(),
            ret: ret.map(|(v, b)| (v, Box::new(f(*b)))),
        },
        CoreExpr::Resume(e) => CoreExpr::Resume(Box::new(f(*e))),
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(f(*body)),
        },
        CoreExpr::While { cond, body } => CoreExpr::While {
            cond: Box::new(f(*cond)),
            body: Box::new(f(*body)),
        },
        CoreExpr::Throw(e) => CoreExpr::Throw(Box::new(f(*e))),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => CoreExpr::TryCatch {
            body: Box::new(f(*body)),
            catch_var,
            handler: Box::new(f(*handler)),
        },
        CoreExpr::RecordMake { fields } => CoreExpr::RecordMake {
            fields: fields.into_iter().map(|(l, v)| (l, f(v))).collect(),
        },
        CoreExpr::RecordGet { record, label } => CoreExpr::RecordGet {
            record: Box::new(f(*record)),
            label,
        },
        CoreExpr::RecordSet {
            record,
            label,
            value,
        } => CoreExpr::RecordSet {
            record: Box::new(f(*record)),
            label,
            value: Box::new(f(*value)),
        },
        leaf => leaf,
    }
}

pub fn rewrite_bottom_up<F>(expr: CoreExpr, f: &mut F) -> CoreExpr
where
    F: FnMut(CoreExpr) -> CoreExpr,
{
    let mapped = map_expr_children(expr, &mut |child| rewrite_bottom_up(child, f));
    f(mapped)
}
