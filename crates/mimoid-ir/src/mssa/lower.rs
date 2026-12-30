use super::*;
use crate::builtins::{
    ASSUME_FAIL_BUILTIN, DIVISION_BY_ZERO_BUILTIN, FIXED_WIDTH_OVERFLOW_BUILTIN,
    INTEGER_OUT_OF_RANGE_BUILTIN, INVALID_CHAR_BUILTIN, MATCH_FAIL_BUILTIN,
    NUMERIC_OVERFLOW_BUILTIN, REINTERPRET_BUILTIN, UNSUPPORTED_BUILTIN, is_backend_builtin,
};
use crate::exact::{EXACT_PREFIX, HEAP_LIMIT_BUILTIN, exact_builtin};
use crate::frontend_ir::MAX_EXACT_INT_WORDS;
use crate::sym::SymId;

pub(super) struct SsaFuncEnv {
    syms: SymTable,
    arities: Vec<usize>,
    purities: Vec<Purity>,
    zero_arity: BitSet,
    small_int: BitSet,
    scalar: BitSet,
    cafs: BTreeSet<String>,
    /// Whether some function takes a `unique_params` argument.
    has_unique_params: bool,
    /// Functions whose results never point to the heap.
    raw_ret: BitSet,
    /// Whether the cells of recursive bindings are counted and reclaimed (ADR 0209).
    count_cycles: bool,
    /// Whether safepoints are inserted and non-WHNF forces may throw (root ADR 0250).
    safepoints: bool,
}

impl SsaFuncEnv {
    pub(super) fn with_capacity(cap: usize) -> Self {
        Self {
            syms: SymTable::with_capacity(cap),
            arities: Vec::with_capacity(cap),
            purities: Vec::with_capacity(cap),
            zero_arity: BitSet::with_bits(cap),
            small_int: BitSet::with_bits(cap),
            scalar: BitSet::with_bits(cap),
            cafs: BTreeSet::new(),
            has_unique_params: false,
            raw_ret: BitSet::with_bits(cap),
            count_cycles: false,
            safepoints: false,
        }
    }

    /// Lowers recursive bindings to `MakeCyclic` instead of `MakeImmortal` (ADR 0209).
    pub(super) fn set_count_cycles(&mut self, on: bool) {
        self.count_cycles = on;
    }

    /// Marks safepoint mode for `Force` and thunk exception checks (root ADR 0250).
    pub(super) fn set_safepoints(&mut self, on: bool) {
        self.safepoints = on;
    }

    /// Marks `name` as a CAF whose references lower to `CafRef` + `Force` (ADR 0162).
    pub(super) fn register_caf(&mut self, name: &str) {
        self.cafs.insert(name.to_owned());
    }

    pub(super) fn is_caf(&self, name: &str) -> bool {
        self.cafs.contains(name)
    }

    pub(super) fn register(&mut self, func: &CoreFunc, mark_zero_arity: bool) {
        let id = self.syms.intern(&func.name);
        let idx = id.as_usize();
        if idx >= self.arities.len() {
            self.arities.resize(idx + 1, 0);
            self.purities.resize(idx + 1, Purity::PartialPure);
        }
        self.arities[idx] = func.params.len();
        self.purities[idx] = func.purity;
        if func.ret_type == ValType::SmallInt {
            self.small_int.insert(idx);
        }
        if func.ret_type == ValType::Scalar {
            self.scalar.insert(idx);
        }
        if is_raw_val_type(func.ret_type) {
            self.raw_ret.insert(idx);
        }
        self.has_unique_params |= !func.unique_params.is_empty();
        if mark_zero_arity && func.params.is_empty() {
            self.zero_arity.insert(idx);
        }
    }

    #[inline]
    fn arity(&self, name: &str) -> Option<usize> {
        self.syms.get(name).map(|id| self.arities[id.as_usize()])
    }

    #[inline]
    pub(super) fn purity(&self, name: &str) -> Option<Purity> {
        self.syms.get(name).map(|id| self.purities[id.as_usize()])
    }

    #[inline]
    fn is_zero_arity(&self, name: &str) -> bool {
        self.syms
            .get(name)
            .is_some_and(|id| self.zero_arity.contains(id.as_usize()))
    }

    #[inline]
    pub(super) fn is_small_int(&self, name: &str) -> bool {
        self.syms
            .get(name)
            .is_some_and(|id| self.small_int.contains(id.as_usize()))
    }

    /// Whether `name` is declared to return a raw integer (root ADR 0170).
    #[inline]
    pub(super) fn is_scalar(&self, name: &str) -> bool {
        self.syms
            .get(name)
            .is_some_and(|id| self.scalar.contains(id.as_usize()))
    }

    /// Whether equal calls of `name` may share one result. A `unique_params` function updates
    /// its argument in place, so programs with one share only raw results (ADR 0177).
    #[inline]
    pub(super) fn can_share_result(&self, name: &str) -> bool {
        !self.has_unique_params
            || self
                .syms
                .get(name)
                .is_some_and(|id| self.raw_ret.contains(id.as_usize()))
    }
}

/// Interprocedural `may_throw` and `TryCatch` reachability analysis result (root ADR 0147).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExceptionAnalysis {
    /// Function name -> whether calling this function may exit with an uncaught exception.
    pub func_may_throw: BTreeMap<String, bool>,
    /// Function name -> whether transitively reachable from the `body` of a reachable `TryCatch`.
    pub reachable_from_try_catch: BTreeSet<String>,
    /// Function name -> whether reachable from program entry points (`main`, `mimoid_entry`, `is_pub`).
    pub reachable_from_entry: BTreeSet<String>,
    /// Whether any reachable function contains a `Throw` or a conservatively throwing host/builtin call.
    pub any_reachable_throw: bool,
}

impl ExceptionAnalysis {
    #[inline]
    pub(super) fn is_func_reachable(&self, name: &str) -> bool {
        self.reachable_from_entry.contains(name) || self.reachable_from_try_catch.contains(name)
    }

    #[inline]
    fn func_may_throw(&self, name: &str) -> bool {
        if !self.any_reachable_throw {
            return false;
        }
        self.func_may_throw.get(name).copied().unwrap_or(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct LocalExcFact {
    force_non_throwing: bool,
    whnf: bool,
    closure_target: Option<String>,
}

impl LocalExcFact {
    const fn unknown() -> Self {
        Self {
            force_non_throwing: false,
            whnf: false,
            closure_target: None,
        }
    }

    const fn whnf() -> Self {
        Self {
            force_non_throwing: true,
            whnf: true,
            closure_target: None,
        }
    }

    fn closure(func: String) -> Self {
        Self {
            force_non_throwing: true,
            whnf: true,
            closure_target: Some(func),
        }
    }

    fn non_throwing_thunk(closure_target: Option<String>) -> Self {
        let is_closure = closure_target.is_some();
        Self {
            force_non_throwing: true,
            whnf: is_closure,
            closure_target,
        }
    }

    fn merge(&self, other: &Self) -> Self {
        Self {
            force_non_throwing: self.force_non_throwing && other.force_non_throwing,
            whnf: self.whnf && other.whnf,
            closure_target: if self.closure_target == other.closure_target {
                self.closure_target.clone()
            } else {
                None
            },
        }
    }
}

#[derive(Clone)]
pub(super) struct LiftedThunk {
    pub(super) func: CoreFunc,
    pub(super) captures: Vec<(String, ValType)>,
    pub(super) cap_exc_facts: Vec<LocalExcFact>,
    pub(super) parent_is_reachable: bool,
    pub(super) parent_in_checked_context: bool,
    /// Origin of the `BlackholeAt` binding this thunk was lifted from (ADR 0161).
    pub(super) origin: Option<crate::mcore::OriginId>,
}

pub(super) struct FuncBuilder<'a> {
    func_name: &'a str,
    syms: &'a SymTable,
    ctors: &'a BTreeMap<String, CtorInfo>,
    host_effects: &'a [CoreHostEffect],
    fn_env: &'a SsaFuncEnv,
    exc_analysis: &'a ExceptionAnalysis,
    returns_float: bool,
    is_reachable_func: bool,
    in_checked_context: bool,
    catch_stack: Vec<BlockId>,
    next_vreg: usize,
    seed_vreg_types: Vec<Option<ValType>>,
    vreg_exc_facts: Vec<LocalExcFact>,
    blocks: Vec<SsaBlock>,
    cur_bb: BlockId,
    loop_header: Option<BlockId>,
    joins: BTreeMap<String, BlockId>,
    forced_from: BTreeMap<VReg, VReg>,
    field_from: BTreeMap<VReg, VReg>,
    alloc_ctor_fields: BTreeMap<VReg, Vec<ValType>>,
    lifted_thunks: &'a mut Vec<LiftedThunk>,
    thunk_counter: &'a mut usize,
    existing_fn_names: &'a mut SymTable,
    stats: &'a mut OptimizationStats,
}

impl<'a> FuncBuilder<'a> {
    fn fresh_vreg(&mut self) -> VReg {
        let r = self.next_vreg;
        self.next_vreg += 1;
        self.seed_vreg_types.push(None);
        self.vreg_exc_facts.push(LocalExcFact::unknown());
        r
    }

    fn set_seed_type(&mut self, reg: VReg, ty: ValType) {
        if reg >= self.seed_vreg_types.len() {
            self.seed_vreg_types.resize(reg + 1, None);
        }
        self.seed_vreg_types[reg] = Some(ty);
    }

    fn set_exc_fact(&mut self, reg: VReg, fact: LocalExcFact) {
        if reg >= self.vreg_exc_facts.len() {
            self.vreg_exc_facts.resize(reg + 1, LocalExcFact::unknown());
        }
        self.vreg_exc_facts[reg] = fact;
    }

    #[inline]
    fn exc_fact(&self, reg: VReg) -> &LocalExcFact {
        static UNKNOWN: LocalExcFact = LocalExcFact::unknown();
        self.vreg_exc_facts.get(reg).unwrap_or(&UNKNOWN)
    }

    #[inline]
    fn exc_should_check_func(&self, func: &str) -> bool {
        self.in_checked_context && self.exc_analysis.func_may_throw(func)
    }

    #[inline]
    fn exc_force_may_throw(&self, src: VReg) -> bool {
        self.in_checked_context
            && if self.fn_env.safepoints {
                !self.exc_fact(src).whnf
            } else {
                !self.exc_fact(src).force_non_throwing
            }
    }

    #[inline]
    fn exc_call_closure_may_throw(&self, closure: VReg) -> bool {
        if !self.in_checked_context {
            return false;
        }
        match self.exc_fact(closure).closure_target.as_deref() {
            Some(target) => self.exc_analysis.func_may_throw(target),
            None => true,
        }
    }

    fn exc_expr_may_throw(&self, expr: &CoreExpr, env: &BTreeMap<String, VReg>) -> bool {
        if !self.in_checked_context {
            return false;
        }
        let mut locals: BTreeMap<&str, LocalExcFact> = env
            .iter()
            .map(|(k, &r)| (k.as_str(), self.exc_fact(r).clone()))
            .collect();
        eval_expr_exc_fact(
            expr,
            self.syms,
            &self.exc_analysis.func_may_throw,
            &self.fn_env.syms,
            &self.fn_env.zero_arity,
            true,
            self.fn_env.safepoints,
            &mut locals,
        )
        .0
    }

    fn exc_expr_may_throw_and_fact(
        &self,
        expr: &CoreExpr,
        env: &BTreeMap<String, VReg>,
    ) -> (bool, LocalExcFact) {
        if !self.in_checked_context {
            return (false, LocalExcFact::unknown());
        }
        let mut locals: BTreeMap<&str, LocalExcFact> = env
            .iter()
            .map(|(k, &r)| (k.as_str(), self.exc_fact(r).clone()))
            .collect();
        eval_expr_exc_fact(
            expr,
            self.syms,
            &self.exc_analysis.func_may_throw,
            &self.fn_env.syms,
            &self.fn_env.zero_arity,
            true,
            self.fn_env.safepoints,
            &mut locals,
        )
    }

    fn new_block(&mut self, params: Vec<VReg>) -> BlockId {
        let id = self.blocks.len();
        self.blocks.push(SsaBlock {
            id,
            params,
            insts: Vec::new(),
            term: SsaTerm::Trap,
        });
        id
    }

    fn emit(&mut self, inst: SsaInst) {
        self.blocks[self.cur_bb].insts.push(inst);
    }

    /// Marks the cell of a recursive binding, whose fields are stored later: a counted
    /// candidate of the cycle collection where the output has one, or an immortal cell
    /// (ADR 0209).
    fn emit_recursive_cell(&mut self, obj: VReg) {
        self.emit(if self.fn_env.count_cycles {
            SsaInst::MakeCyclic { obj }
        } else {
            SsaInst::MakeImmortal { obj }
        });
    }

    fn set_term(&mut self, term: SsaTerm) {
        self.blocks[self.cur_bb].term = term;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_func(
    func: &CoreFunc,
    syms: &SymTable,
    thunk_captures: &[(String, ValType)],
    cap_exc_facts: &[LocalExcFact],
    ctors: &BTreeMap<String, CtorInfo>,
    host_effects: &[CoreHostEffect],
    fn_env: &SsaFuncEnv,
    exc_analysis: &ExceptionAnalysis,
    is_reachable_func: bool,
    in_checked_context: bool,
    lifted_thunks: &mut Vec<LiftedThunk>,
    thunk_counter: &mut usize,
    existing_fn_names: &mut SymTable,
    stats: &mut OptimizationStats,
) -> Result<(SsaFunc, BTreeMap<VReg, Vec<ValType>>), LowerError> {
    let has_self_tail = contains_self_tail_call(&func.body, syms, &func.name, func.params.len());
    let mut builder = FuncBuilder {
        func_name: &func.name,
        syms,
        ctors,
        host_effects,
        fn_env,
        exc_analysis,
        returns_float: func.ret_type == ValType::Float64,
        is_reachable_func,
        in_checked_context,
        catch_stack: Vec::new(),
        next_vreg: 0,
        seed_vreg_types: Vec::new(),
        vreg_exc_facts: Vec::new(),
        blocks: Vec::new(),
        cur_bb: 0,
        loop_header: None,
        joins: BTreeMap::new(),
        forced_from: BTreeMap::new(),
        field_from: BTreeMap::new(),
        alloc_ctor_fields: BTreeMap::new(),
        lifted_thunks,
        thunk_counter,
        existing_fn_names,
        stats,
    };

    let mut params = Vec::with_capacity(func.params.len());
    let mut env = BTreeMap::new();
    for (idx, p) in func.params.iter().enumerate() {
        let r = builder.fresh_vreg();
        let pty = func
            .param_types
            .get(idx)
            .copied()
            .unwrap_or(ValType::Unknown);
        builder.set_seed_type(r, pty);
        params.push(r);
        env.insert(p.clone(), r);
    }

    let entry = builder.new_block(Vec::new());
    builder.cur_bb = entry;

    if !thunk_captures.is_empty() {
        let self_reg = params[0];
        for (i, (cname, cty)) in thunk_captures.iter().enumerate() {
            let cr = builder.fresh_vreg();
            builder.set_seed_type(cr, *cty);
            if let Some(fact) = cap_exc_facts.get(i) {
                builder.set_exc_fact(cr, fact.clone());
            }
            builder.emit(SsaInst::LoadField {
                dst: cr,
                src: self_reg,
                index: i + 1,
            });
            env.insert(cname.clone(), cr);
        }
    }

    if has_self_tail {
        let mut loop_params = Vec::with_capacity(func.params.len());
        let mut loop_env = BTreeMap::new();
        for (idx, p) in func.params.iter().enumerate() {
            let lr = builder.fresh_vreg();
            let pty = func
                .param_types
                .get(idx)
                .copied()
                .unwrap_or(ValType::Unknown);
            builder.set_seed_type(lr, pty);
            loop_params.push(lr);
            loop_env.insert(p.clone(), lr);
        }
        let header = builder.new_block(loop_params);
        builder.set_term(SsaTerm::Br {
            target: header,
            args: params.clone(),
        });
        builder.cur_bb = header;
        builder.loop_header = Some(header);
        builder.stats.loops_lowered += 1;
        lower_tail_expr(&mut builder, &func.body, &loop_env, None)?;
    } else {
        lower_tail_expr(&mut builder, &func.body, &env, None)?;
    }

    let mut borrowed_params = BTreeSet::new();
    for (idx, &r) in params.iter().enumerate() {
        if !is_vreg_reused(&builder.blocks, r) {
            borrowed_params.insert(idx);
        }
    }

    let mut vreg_types = vec![ValType::Unknown; builder.next_vreg];
    for (idx, seed) in builder.seed_vreg_types.into_iter().enumerate() {
        if let Some(ty) = seed
            && idx < vreg_types.len()
        {
            vreg_types[idx] = ty;
        }
    }

    Ok((
        SsaFunc {
            name: func.name.clone(),
            is_pub: func.is_pub,
            params,
            borrowed_params,
            unique_params: func.unique_params.clone(),
            returns_bounce: false,
            step_func: None,
            blocks: builder.blocks,
            num_vregs: builder.next_vreg,
            vreg_types,
            ret_type: func.ret_type,
            purity: func.purity,
        },
        builder.alloc_ctor_fields,
    ))
}

pub(super) fn is_vreg_reused(blocks: &[SsaBlock], reg: VReg) -> bool {
    let mut visited = BTreeSet::new();
    let mut worklist = vec![reg];
    while let Some(v) = worklist.pop() {
        if !visited.insert(v) {
            continue;
        }
        for b in blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::DropReuse { src, .. } if *src == v => return true,
                    SsaInst::AllocReuse {
                        token,
                        guaranteed_unique: true,
                        ..
                    } if *token == v => return true,
                    SsaInst::Copy { dst, src } if *src == v => worklist.push(*dst),
                    _ => {}
                }
            }
            let mut forward = |target: BlockId, args: &[VReg]| {
                if let Some(tb) = blocks.get(target) {
                    for (idx, &a) in args.iter().enumerate() {
                        if a == v
                            && let Some(&param) = tb.params.get(idx)
                        {
                            worklist.push(param);
                        }
                    }
                }
            };
            match &b.term {
                SsaTerm::Br { target, args } => forward(*target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    forward(*then_target, then_args);
                    forward(*else_target, else_args);
                }
                _ => {}
            }
        }
    }
    false
}

/// Computes interprocedural `may_throw` and `TryCatch` reachability for a `CoreProgram` (root ADR 0147).
#[must_use]
pub fn analyze_exceptions(core: &CoreProgram) -> ExceptionAnalysis {
    analyze_exceptions_with_safepoints(core, false)
}

/// Computes interprocedural `may_throw` and `TryCatch` reachability with optional safepoint
/// seeding (root ADR 0147, 0250). When `safepoints` is `true`, functions receiving safepoints
/// start as `may_throw = true` and thunk forcing is treated as may-throw unless WHNF.
#[must_use]
pub fn analyze_exceptions_with_safepoints(
    core: &CoreProgram,
    safepoints: bool,
) -> ExceptionAnalysis {
    if core.funcs.is_empty() {
        return ExceptionAnalysis::default();
    }
    let safepoint_funcs = if safepoints {
        super::safepoint::core_safepoint_funcs(core)
    } else {
        BTreeSet::new()
    };

    let mut name_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    let mut syms = SymTable::with_capacity(core.funcs.len());
    let mut zero_arity = BitSet::with_bits(core.funcs.len());
    for (idx, f) in core.funcs.iter().enumerate() {
        name_to_idx.insert(f.name.as_str(), idx);
        let id = syms.intern(&f.name);
        if f.params.is_empty() {
            zero_arity.insert(id.as_usize());
        }
    }

    // 1. Entry roots (main / mimoid_entry / is_pub); if none exist, conservatively treat all funcs as roots.
    let mut reachable_entry = vec![false; core.funcs.len()];
    let mut queue = std::collections::VecDeque::new();
    for (idx, f) in core.funcs.iter().enumerate() {
        if f.is_pub || f.name == "main" || f.name == "mimoid_entry" {
            reachable_entry[idx] = true;
            queue.push_back(idx);
        }
    }
    if queue.is_empty() {
        for (idx, flag) in reachable_entry.iter_mut().enumerate() {
            *flag = true;
            queue.push_back(idx);
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); core.funcs.len()];
    let mut seen_entry = vec![false; core.funcs.len()];
    for &idx in &queue {
        seen_entry[idx] = true;
    }
    while let Some(idx) = queue.pop_front() {
        let mut locals = BTreeSet::new();
        for p in &core.funcs[idx].params {
            locals.insert(p.as_str());
        }
        let mut refs = BTreeSet::new();
        collect_func_refs_for_exc(
            &core.funcs[idx].body,
            &core.syms,
            &name_to_idx,
            &mut locals,
            &mut refs,
        );
        for target in refs {
            adj[idx].push(target);
            if !seen_entry[target] {
                seen_entry[target] = true;
                reachable_entry[target] = true;
                queue.push_back(target);
            }
        }
    }

    // 2. Check if any reachable function contains a direct throw source (Throw / Perform / BuiltinCall / unknown App)
    //    or, in safepoint mode, hosts a safepoint (root ADR 0250).
    let mut any_reachable_throw = false;
    for (idx, f) in core.funcs.iter().enumerate() {
        if !reachable_entry[idx] {
            continue;
        }
        if safepoints && safepoint_funcs.contains(&f.name) {
            any_reachable_throw = true;
            break;
        }
        let mut locals = BTreeSet::new();
        for p in &f.params {
            locals.insert(p.as_str());
        }
        if has_direct_throw_source(&f.body, &core.syms, &name_to_idx, &mut locals) {
            any_reachable_throw = true;
            break;
        }
    }

    let reachable_from_entry: BTreeSet<String> = core
        .funcs
        .iter()
        .enumerate()
        .filter(|(idx, _)| reachable_entry[*idx])
        .map(|(_, f)| f.name.clone())
        .collect();

    if !any_reachable_throw {
        let func_may_throw = core.funcs.iter().map(|f| (f.name.clone(), false)).collect();
        return ExceptionAnalysis {
            func_may_throw,
            reachable_from_try_catch: BTreeSet::new(),
            reachable_from_entry,
            any_reachable_throw: false,
        };
    }

    // 3. Least fixed-point for func_may_throw (starting from false for every defined function).
    // Build reverse adjacency so worklist only re-evaluates callers whose callee flipped to true.
    let mut rev_adj: Vec<Vec<usize>> = vec![Vec::new(); core.funcs.len()];
    for (caller, callees) in adj.iter().enumerate() {
        for &callee in callees {
            rev_adj[callee].push(caller);
        }
    }

    let mut func_may_throw: BTreeMap<String, bool> = core
        .funcs
        .iter()
        .map(|f| {
            (
                f.name.clone(),
                safepoints && safepoint_funcs.contains(&f.name),
            )
        })
        .collect();
    let mut in_work = vec![false; core.funcs.len()];
    let mut work = std::collections::VecDeque::new();
    for (idx, &is_reach) in reachable_entry.iter().enumerate() {
        if is_reach {
            in_work[idx] = true;
            work.push_back(idx);
        }
    }
    while let Some(idx) = work.pop_front() {
        in_work[idx] = false;
        let f = &core.funcs[idx];
        let mut locals: BTreeMap<&str, LocalExcFact> = f
            .params
            .iter()
            .map(|p| (p.as_str(), LocalExcFact::unknown()))
            .collect();
        let (may_throw, _) = eval_expr_exc_fact(
            &f.body,
            &core.syms,
            &func_may_throw,
            &syms,
            &zero_arity,
            true,
            safepoints,
            &mut locals,
        );
        if may_throw && !func_may_throw.get(&f.name).copied().unwrap_or(false) {
            func_may_throw.insert(f.name.clone(), true);
            for &caller in &rev_adj[idx] {
                if reachable_entry[caller] && !in_work[caller] {
                    in_work[caller] = true;
                    work.push_back(caller);
                }
            }
        }
    }

    // 4. Compute reachable_from_try_catch (seeded only from non-pruned TryCatch bodies in reachable funcs).
    let mut catch_reach = vec![false; core.funcs.len()];
    let mut catch_queue = std::collections::VecDeque::new();
    for (idx, f) in core.funcs.iter().enumerate() {
        if !reachable_entry[idx] {
            continue;
        }
        let mut locals: BTreeMap<&str, LocalExcFact> = f
            .params
            .iter()
            .map(|p| (p.as_str(), LocalExcFact::unknown()))
            .collect();
        let mut seeds = BTreeSet::new();
        collect_try_catch_seeds(
            &f.body,
            &core.syms,
            &name_to_idx,
            &func_may_throw,
            &syms,
            &zero_arity,
            safepoints,
            &mut locals,
            &mut seeds,
        );
        for target in seeds {
            if !catch_reach[target] {
                catch_reach[target] = true;
                catch_queue.push_back(target);
            }
        }
    }
    while let Some(idx) = catch_queue.pop_front() {
        for &target in &adj[idx] {
            if !catch_reach[target] {
                catch_reach[target] = true;
                catch_queue.push_back(target);
            }
        }
    }
    let reachable_from_try_catch: BTreeSet<String> = core
        .funcs
        .iter()
        .enumerate()
        .filter(|(idx, _)| catch_reach[*idx])
        .map(|(_, f)| f.name.clone())
        .collect();

    ExceptionAnalysis {
        func_may_throw,
        reachable_from_try_catch,
        reachable_from_entry,
        any_reachable_throw: true,
    }
}

pub(super) fn collect_func_refs_for_exc<'a>(
    expr: &'a CoreExpr,
    syms: &'a SymTable,
    name_to_idx: &BTreeMap<&str, usize>,
    locals: &mut BTreeSet<&'a str>,
    refs: &mut BTreeSet<usize>,
) {
    match expr {
        CoreExpr::Var(name) => {
            let s = syms.resolve(*name);
            if !locals.contains(s)
                && let Some(&idx) = name_to_idx.get(s)
            {
                refs.insert(idx);
            }
        }
        CoreExpr::App { func, args, .. } => {
            if let Some(&idx) = name_to_idx.get(syms.resolve(*func)) {
                refs.insert(idx);
            }
            for a in args {
                collect_func_refs_for_exc(a, syms, name_to_idx, locals, refs);
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(&idx) = name_to_idx.get(syms.resolve(*func)) {
                refs.insert(idx);
            }
            for c in captures {
                collect_func_refs_for_exc(c, syms, name_to_idx, locals, refs);
            }
        }
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            collect_func_refs_for_exc(value, syms, name_to_idx, locals, refs);
            let s = syms.resolve(*name);
            let inserted = locals.insert(s);
            collect_func_refs_for_exc(body, syms, name_to_idx, locals, refs);
            if inserted {
                locals.remove(s);
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inserted = Vec::with_capacity(bindings.len());
            for b in bindings {
                let s = syms.resolve(b.name);
                if locals.insert(s) {
                    inserted.push(s);
                }
            }
            for b in bindings {
                collect_func_refs_for_exc(&b.value, syms, name_to_idx, locals, refs);
            }
            collect_func_refs_for_exc(body, syms, name_to_idx, locals, refs);
            for n in inserted {
                locals.remove(n);
            }
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut inserted = Vec::with_capacity(params.len());
            for p in params {
                let s = syms.resolve(*p);
                if locals.insert(s) {
                    inserted.push(s);
                }
            }
            collect_func_refs_for_exc(body, syms, name_to_idx, locals, refs);
            for n in inserted {
                locals.remove(n);
            }
            collect_func_refs_for_exc(cont, syms, name_to_idx, locals, refs);
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Throw(e)
        | CoreExpr::Assume { body: e, .. } => {
            collect_func_refs_for_exc(e, syms, name_to_idx, locals, refs);
        }
        CoreExpr::While { cond, body } => {
            collect_func_refs_for_exc(cond, syms, name_to_idx, locals, refs);
            collect_func_refs_for_exc(body, syms, name_to_idx, locals, refs);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_func_refs_for_exc(a, syms, name_to_idx, locals, refs);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_func_refs_for_exc(closure, syms, name_to_idx, locals, refs);
            for a in args {
                collect_func_refs_for_exc(a, syms, name_to_idx, locals, refs);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_func_refs_for_exc(cond, syms, name_to_idx, locals, refs);
            collect_func_refs_for_exc(then_br, syms, name_to_idx, locals, refs);
            collect_func_refs_for_exc(else_br, syms, name_to_idx, locals, refs);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_func_refs_for_exc(scrutinee, syms, name_to_idx, locals, refs);
            for alt in alts {
                let mut inserted = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    let s = syms.resolve(*b);
                    if locals.insert(s) {
                        inserted.push(s);
                    }
                }
                collect_func_refs_for_exc(&alt.body, syms, name_to_idx, locals, refs);
                for n in inserted {
                    locals.remove(n);
                }
            }
            if let Some(d) = default {
                collect_func_refs_for_exc(d, syms, name_to_idx, locals, refs);
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            collect_func_refs_for_exc(body, syms, name_to_idx, locals, refs);
            let s = syms.resolve(*catch_var);
            let inserted = locals.insert(s);
            collect_func_refs_for_exc(handler, syms, name_to_idx, locals, refs);
            if inserted {
                locals.remove(s);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_func_refs_for_exc(body, syms, name_to_idx, locals, refs);
            for h in handlers {
                let mut inserted = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    let s = syms.resolve(*p);
                    if locals.insert(s) {
                        inserted.push(s);
                    }
                }
                collect_func_refs_for_exc(&h.body, syms, name_to_idx, locals, refs);
                for n in inserted {
                    locals.remove(n);
                }
            }
            if let Some((rname, rbody)) = ret {
                let s = syms.resolve(*rname);
                let inserted = locals.insert(s);
                collect_func_refs_for_exc(rbody, syms, name_to_idx, locals, refs);
                if inserted {
                    locals.remove(s);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn has_direct_throw_source<'a>(
    expr: &'a CoreExpr,
    syms: &'a SymTable,
    name_to_idx: &BTreeMap<&str, usize>,
    locals: &mut BTreeSet<&'a str>,
) -> bool {
    match expr {
        CoreExpr::BuiltinCall { name, args } if syms.resolve(*name) == REINTERPRET_BUILTIN => args
            .iter()
            .any(|a| has_direct_throw_source(a, syms, name_to_idx, locals)),
        CoreExpr::Throw(_)
        | CoreExpr::Perform { .. }
        | CoreExpr::HostCall { .. }
        | CoreExpr::BuiltinCall { .. } => true,
        CoreExpr::App { func, args, .. } => {
            !name_to_idx.contains_key(syms.resolve(*func))
                || args
                    .iter()
                    .any(|a| has_direct_throw_source(a, syms, name_to_idx, locals))
        }
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            if has_direct_throw_source(value, syms, name_to_idx, locals) {
                return true;
            }
            let s = syms.resolve(*name);
            let inserted = locals.insert(s);
            let res = has_direct_throw_source(body, syms, name_to_idx, locals);
            if inserted {
                locals.remove(s);
            }
            res
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inserted = Vec::with_capacity(bindings.len());
            for b in bindings {
                let s = syms.resolve(b.name);
                if locals.insert(s) {
                    inserted.push(s);
                }
            }
            let res = bindings
                .iter()
                .any(|b| has_direct_throw_source(&b.value, syms, name_to_idx, locals))
                || has_direct_throw_source(body, syms, name_to_idx, locals);
            for n in inserted {
                locals.remove(n);
            }
            res
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut inserted = Vec::with_capacity(params.len());
            for p in params {
                let s = syms.resolve(*p);
                if locals.insert(s) {
                    inserted.push(s);
                }
            }
            let b_res = has_direct_throw_source(body, syms, name_to_idx, locals);
            for n in inserted {
                locals.remove(n);
            }
            b_res || has_direct_throw_source(cont, syms, name_to_idx, locals)
        }
        CoreExpr::While { cond, body } => {
            has_direct_throw_source(cond, syms, name_to_idx, locals)
                || has_direct_throw_source(body, syms, name_to_idx, locals)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            has_direct_throw_source(e, syms, name_to_idx, locals)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| has_direct_throw_source(a, syms, name_to_idx, locals)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_direct_throw_source(closure, syms, name_to_idx, locals)
                || args
                    .iter()
                    .any(|a| has_direct_throw_source(a, syms, name_to_idx, locals))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_direct_throw_source(cond, syms, name_to_idx, locals)
                || has_direct_throw_source(then_br, syms, name_to_idx, locals)
                || has_direct_throw_source(else_br, syms, name_to_idx, locals)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if has_direct_throw_source(scrutinee, syms, name_to_idx, locals) {
                return true;
            }
            for alt in alts {
                let mut inserted = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    let s = syms.resolve(*b);
                    if locals.insert(s) {
                        inserted.push(s);
                    }
                }
                let res = has_direct_throw_source(&alt.body, syms, name_to_idx, locals);
                for n in inserted {
                    locals.remove(n);
                }
                if res {
                    return true;
                }
            }
            default
                .as_deref()
                .is_some_and(|d| has_direct_throw_source(d, syms, name_to_idx, locals))
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            if has_direct_throw_source(body, syms, name_to_idx, locals) {
                return true;
            }
            let s = syms.resolve(*catch_var);
            let inserted = locals.insert(s);
            let res = has_direct_throw_source(handler, syms, name_to_idx, locals);
            if inserted {
                locals.remove(s);
            }
            res
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if has_direct_throw_source(body, syms, name_to_idx, locals) {
                return true;
            }
            for h in handlers {
                let mut inserted = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    let s = syms.resolve(*p);
                    if locals.insert(s) {
                        inserted.push(s);
                    }
                }
                let res = has_direct_throw_source(&h.body, syms, name_to_idx, locals);
                for n in inserted {
                    locals.remove(n);
                }
                if res {
                    return true;
                }
            }
            if let Some((rname, rbody)) = ret {
                let s = syms.resolve(*rname);
                let inserted = locals.insert(s);
                let res = has_direct_throw_source(rbody, syms, name_to_idx, locals);
                if inserted {
                    locals.remove(s);
                }
                if res {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

pub(super) fn eval_expr_exc_fact<'a>(
    expr: &'a CoreExpr,
    core_syms: &'a SymTable,
    func_may_throw: &BTreeMap<String, bool>,
    syms: &SymTable,
    zero_arity: &BitSet,
    any_reachable_throw: bool,
    safepoints: bool,
    locals: &mut BTreeMap<&'a str, LocalExcFact>,
) -> (bool, LocalExcFact) {
    if !any_reachable_throw {
        return (false, LocalExcFact::unknown());
    }
    match expr {
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::FloatLit(_)
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::UnitLit
        | CoreExpr::Erased => (false, LocalExcFact::whnf()),
        CoreExpr::Var(name) => {
            let s = core_syms.resolve(*name);
            if let Some(fact) = locals.get(s) {
                (false, fact.clone())
            } else if let Some(id) = syms.get(s) {
                if zero_arity.contains(id.as_usize()) {
                    let throws = func_may_throw.get(s).copied().unwrap_or(true);
                    (throws, LocalExcFact::unknown())
                } else {
                    (false, LocalExcFact::closure(s.to_owned()))
                }
            } else {
                (true, LocalExcFact::unknown())
            }
        }
        CoreExpr::Throw(inner) => {
            let _ = eval_expr_exc_fact(
                inner,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            (true, LocalExcFact::unknown())
        }
        CoreExpr::MakeEffectWitness { .. } => (true, LocalExcFact::unknown()),
        CoreExpr::Perform { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::BuiltinCall { args, .. } => {
            for a in args {
                let _ = eval_expr_exc_fact(
                    a,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                );
            }
            (true, LocalExcFact::unknown())
        }
        CoreExpr::App { func, args, .. } => {
            let mut throws = func_may_throw
                .get(core_syms.resolve(*func))
                .copied()
                .unwrap_or(true);
            for a in args {
                throws |= eval_expr_exc_fact(
                    a,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let (mut throws, c_fact) = eval_expr_exc_fact(
                closure,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            throws |= match c_fact.closure_target.as_deref() {
                Some(target) => func_may_throw.get(target).copied().unwrap_or(true),
                None => true,
            };
            for a in args {
                throws |= eval_expr_exc_fact(
                    a,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::Force(inner) => {
            let (inner_throws, fact) = eval_expr_exc_fact(
                inner,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            let throws = inner_throws
                || if safepoints {
                    !fact.whnf
                } else {
                    !fact.force_non_throwing
                };
            let res_fact = if let Some(target) = fact.closure_target {
                LocalExcFact::closure(target)
            } else if fact.whnf {
                LocalExcFact::whnf()
            } else {
                LocalExcFact::unknown()
            };
            (throws, res_fact)
        }
        CoreExpr::Prim { args, .. } | CoreExpr::MakeCon { fields: args, .. } => {
            let mut throws = false;
            for a in args {
                throws |= eval_expr_exc_fact(
                    a,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
            }
            (throws, LocalExcFact::whnf())
        }
        CoreExpr::Closure { func, captures } => {
            let mut throws = false;
            for c in captures {
                throws |= eval_expr_exc_fact(
                    c,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
            }
            (
                throws,
                LocalExcFact::closure(core_syms.resolve(*func).to_owned()),
            )
        }
        CoreExpr::Assume { body, .. } => eval_expr_exc_fact(
            body,
            core_syms,
            func_may_throw,
            syms,
            zero_arity,
            true,
            safepoints,
            locals,
        ),
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let (v_throws, v_fact) = eval_expr_exc_fact(
                value,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            let s = core_syms.resolve(*name);
            let prev = locals.insert(s, v_fact);
            let (b_throws, b_fact) = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            match prev {
                Some(old) => {
                    locals.insert(s, old);
                }
                None => {
                    locals.remove(s);
                }
            }
            (v_throws || b_throws, b_fact)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            let (v_throws, v_fact) = eval_expr_exc_fact(
                value,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            let thunk_fact = if !safepoints && !v_throws {
                LocalExcFact::non_throwing_thunk(v_fact.closure_target)
            } else {
                LocalExcFact::unknown()
            };
            let s = core_syms.resolve(*name);
            let prev = locals.insert(s, thunk_fact);
            let (b_throws, b_fact) = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            match prev {
                Some(old) => {
                    locals.insert(s, old);
                }
                None => {
                    locals.remove(s);
                }
            }
            (b_throws, b_fact)
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut prevs = Vec::with_capacity(bindings.len());
            for b in bindings {
                let init = match &b.value {
                    CoreExpr::Closure { func, .. } => {
                        LocalExcFact::closure(core_syms.resolve(*func).to_owned())
                    }
                    CoreExpr::MakeCon { .. } => LocalExcFact::whnf(),
                    _ => LocalExcFact::unknown(),
                };
                let s = core_syms.resolve(b.name);
                prevs.push((s, locals.insert(s, init)));
            }
            let (b_throws, b_fact) = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            // Any MakeCon/Closure initializer itself evaluates its fields/captures eagerly at allocation time.
            let mut init_throws = false;
            for b in bindings {
                match &b.value {
                    CoreExpr::MakeCon { fields, .. } => {
                        for f in fields {
                            init_throws |= eval_expr_exc_fact(
                                f,
                                core_syms,
                                func_may_throw,
                                syms,
                                zero_arity,
                                true,
                                safepoints,
                                locals,
                            )
                            .0;
                        }
                    }
                    CoreExpr::Closure { captures, .. } => {
                        for c in captures {
                            init_throws |= eval_expr_exc_fact(
                                c,
                                core_syms,
                                func_may_throw,
                                syms,
                                zero_arity,
                                true,
                                safepoints,
                                locals,
                            )
                            .0;
                        }
                    }
                    _ => {}
                }
            }
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
            (init_throws || b_throws, b_fact)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_throws = eval_expr_exc_fact(
                cond,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            )
            .0;
            let (t_throws, t_fact) = eval_expr_exc_fact(
                then_br,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            let (e_throws, e_fact) = eval_expr_exc_fact(
                else_br,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            (c_throws || t_throws || e_throws, t_fact.merge(&e_fact))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let mut throws = eval_expr_exc_fact(
                scrutinee,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            )
            .0;
            let mut merged: Option<LocalExcFact> = None;
            for alt in alts {
                let mut prevs = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    let s = core_syms.resolve(*b);
                    prevs.push((s, locals.insert(s, LocalExcFact::unknown())));
                }
                let (a_throws, a_fact) = eval_expr_exc_fact(
                    &alt.body,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                );
                throws |= a_throws;
                merged = Some(match merged {
                    Some(m) => m.merge(&a_fact),
                    None => a_fact,
                });
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some(d) = default {
                let (d_throws, d_fact) = eval_expr_exc_fact(
                    d,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                );
                throws |= d_throws;
                merged = Some(match merged {
                    Some(m) => m.merge(&d_fact),
                    None => d_fact,
                });
            }
            (throws, merged.unwrap_or_else(LocalExcFact::whnf))
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut prevs = Vec::with_capacity(params.len());
            for p in params {
                let s = core_syms.resolve(*p);
                prevs.push((s, locals.insert(s, LocalExcFact::unknown())));
            }
            let (b_throws, b_fact) = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
            let (c_throws, c_fact) = eval_expr_exc_fact(
                cont,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            (b_throws || c_throws, b_fact.merge(&c_fact))
        }
        CoreExpr::Jump { args, .. } => {
            let mut throws = false;
            for a in args {
                throws |= eval_expr_exc_fact(
                    a,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::While { cond, body } => {
            let c_throws = eval_expr_exc_fact(
                cond,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            )
            .0;
            let b_throws = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            )
            .0;
            (c_throws || b_throws, LocalExcFact::whnf())
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let (body_throws, body_fact) = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            if !body_throws {
                return (false, body_fact);
            }
            let s = core_syms.resolve(*catch_var);
            let prev = locals.insert(s, LocalExcFact::unknown());
            let (h_throws, h_fact) = eval_expr_exc_fact(
                handler,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            match prev {
                Some(old) => {
                    locals.insert(s, old);
                }
                None => {
                    locals.remove(s);
                }
            }
            (h_throws, body_fact.merge(&h_fact))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut throws = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            )
            .0;
            for h in handlers {
                let mut prevs = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    let s = core_syms.resolve(*p);
                    prevs.push((s, locals.insert(s, LocalExcFact::unknown())));
                }
                throws |= eval_expr_exc_fact(
                    &h.body,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some((rname, rbody)) = ret {
                let s = core_syms.resolve(*rname);
                let prev = locals.insert(s, LocalExcFact::unknown());
                throws |= eval_expr_exc_fact(
                    rbody,
                    core_syms,
                    func_may_throw,
                    syms,
                    zero_arity,
                    true,
                    safepoints,
                    locals,
                )
                .0;
                match prev {
                    Some(old) => {
                        locals.insert(s, old);
                    }
                    None => {
                        locals.remove(s);
                    }
                }
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::Resume(e) => {
            let throws = eval_expr_exc_fact(
                e,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            )
            .0;
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::RecordMake { .. } | CoreExpr::RecordGet { .. } | CoreExpr::RecordSet { .. } => {
            (false, LocalExcFact::unknown())
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_try_catch_seeds<'a>(
    expr: &'a CoreExpr,
    core_syms: &'a SymTable,
    name_to_idx: &BTreeMap<&str, usize>,
    func_may_throw: &BTreeMap<String, bool>,
    syms: &SymTable,
    zero_arity: &BitSet,
    safepoints: bool,
    locals: &mut BTreeMap<&'a str, LocalExcFact>,
    seeds: &mut BTreeSet<usize>,
) {
    match expr {
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let (body_throws, _) = eval_expr_exc_fact(
                body,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            if body_throws {
                let mut local_names: BTreeSet<&str> = locals.keys().copied().collect();
                collect_func_refs_for_exc(body, core_syms, name_to_idx, &mut local_names, seeds);
            }
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            let s = core_syms.resolve(*catch_var);
            let prev = locals.insert(s, LocalExcFact::unknown());
            collect_try_catch_seeds(
                handler,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            match prev {
                Some(old) => {
                    locals.insert(s, old);
                }
                None => {
                    locals.remove(s);
                }
            }
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            collect_try_catch_seeds(
                value,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            let (_, v_fact) = eval_expr_exc_fact(
                value,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            let s = core_syms.resolve(*name);
            let prev = locals.insert(s, v_fact);
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            match prev {
                Some(old) => {
                    locals.insert(s, old);
                }
                None => {
                    locals.remove(s);
                }
            }
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            collect_try_catch_seeds(
                value,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            let (v_throws, v_fact) = eval_expr_exc_fact(
                value,
                core_syms,
                func_may_throw,
                syms,
                zero_arity,
                true,
                safepoints,
                locals,
            );
            let fact = if !safepoints && !v_throws {
                LocalExcFact::non_throwing_thunk(v_fact.closure_target)
            } else {
                LocalExcFact::unknown()
            };
            let s = core_syms.resolve(*name);
            let prev = locals.insert(s, fact);
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            match prev {
                Some(old) => {
                    locals.insert(s, old);
                }
                None => {
                    locals.remove(s);
                }
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut prevs = Vec::with_capacity(bindings.len());
            for b in bindings {
                let init = match &b.value {
                    CoreExpr::Closure { func, .. } => {
                        LocalExcFact::closure(core_syms.resolve(*func).to_owned())
                    }
                    CoreExpr::MakeCon { .. } => LocalExcFact::whnf(),
                    _ => LocalExcFact::unknown(),
                };
                let s = core_syms.resolve(b.name);
                prevs.push((s, locals.insert(s, init)));
            }
            for b in bindings {
                collect_try_catch_seeds(
                    &b.value,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
            }
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            for e in [cond, then_br, else_br] {
                collect_try_catch_seeds(
                    e,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_try_catch_seeds(
                scrutinee,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            for alt in alts {
                let mut prevs = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    let s = core_syms.resolve(*b);
                    prevs.push((s, locals.insert(s, LocalExcFact::unknown())));
                }
                collect_try_catch_seeds(
                    &alt.body,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some(d) = default {
                collect_try_catch_seeds(
                    d,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut prevs = Vec::with_capacity(params.len());
            for p in params {
                let s = core_syms.resolve(*p);
                prevs.push((s, locals.insert(s, LocalExcFact::unknown())));
            }
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
            collect_try_catch_seeds(
                cont,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
        }
        CoreExpr::While { cond, body } => {
            collect_try_catch_seeds(
                cond,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Throw(e)
        | CoreExpr::Assume { body: e, .. } => {
            collect_try_catch_seeds(
                e,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_try_catch_seeds(
                    a,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_try_catch_seeds(
                closure,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            for a in args {
                collect_try_catch_seeds(
                    a,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_try_catch_seeds(
                body,
                core_syms,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                safepoints,
                locals,
                seeds,
            );
            for h in handlers {
                let mut prevs = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    let s = core_syms.resolve(*p);
                    prevs.push((s, locals.insert(s, LocalExcFact::unknown())));
                }
                collect_try_catch_seeds(
                    &h.body,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some((rname, rbody)) = ret {
                let s = core_syms.resolve(*rname);
                let prev = locals.insert(s, LocalExcFact::unknown());
                collect_try_catch_seeds(
                    rbody,
                    core_syms,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    safepoints,
                    locals,
                    seeds,
                );
                match prev {
                    Some(old) => {
                        locals.insert(s, old);
                    }
                    None => {
                        locals.remove(s);
                    }
                }
            }
        }
        _ => {}
    }
}

pub(super) fn cleanup_dead_exc_checks(program: &mut SsaProgram) {
    let may_set_exc = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::ExcThrow { .. }
                        | SsaInst::HostCall { .. }
                        | SsaInst::Builtin { .. }
                        | SsaInst::Safepoint
                ) && !matches!(i, SsaInst::Builtin { name, .. } if name == REINTERPRET_BUILTIN)
            })
        })
    });
    if !may_set_exc {
        for f in &mut program.funcs {
            let mut fn_changed = false;
            for b in &mut f.blocks {
                let mut exc_flags = BTreeSet::new();
                b.insts.retain(|i| match i {
                    SsaInst::ExcCheck { dst } => {
                        exc_flags.insert(*dst);
                        fn_changed = true;
                        false
                    }
                    SsaInst::ExcTake { .. } => {
                        fn_changed = true;
                        false
                    }
                    _ => true,
                });
                if !exc_flags.is_empty()
                    && let SsaTerm::CondBr {
                        cond,
                        else_target,
                        else_args,
                        ..
                    } = &b.term
                    && exc_flags.contains(cond)
                {
                    b.term = SsaTerm::Br {
                        target: *else_target,
                        args: else_args.clone(),
                    };
                    fn_changed = true;
                }
            }
            if fn_changed {
                cfg::compact_func(f);
            }
        }
        return;
    }

    for f in &mut program.funcs {
        if f.blocks.len() < 2 {
            continue;
        }
        let live = compute_reachable_blocks(&f.blocks);
        let has_dead_exc = f.blocks.iter().enumerate().any(|(idx, b)| {
            !live[idx]
                && b.insts.iter().any(|i| {
                    matches!(
                        i,
                        SsaInst::ExcCheck { .. }
                            | SsaInst::ExcTake { .. }
                            | SsaInst::ExcThrow { .. }
                    )
                })
        });
        if has_dead_exc {
            cfg::compact_func(f);
        }
    }
}

pub(super) fn contains_self_tail_call(
    expr: &CoreExpr,
    syms: &SymTable,
    func_name: &str,
    expected_arity: usize,
) -> bool {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => *is_tail && syms.resolve(*func) == func_name && args.len() == expected_arity,
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::Assume { body, .. } => {
            contains_self_tail_call(body, syms, func_name, expected_arity)
        }
        CoreExpr::If {
            then_br, else_br, ..
        } => {
            contains_self_tail_call(then_br, syms, func_name, expected_arity)
                || contains_self_tail_call(else_br, syms, func_name, expected_arity)
        }
        CoreExpr::Case { alts, default, .. } => {
            alts.iter()
                .any(|a| contains_self_tail_call(&a.body, syms, func_name, expected_arity))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_self_tail_call(d, syms, func_name, expected_arity))
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_self_tail_call(body, syms, func_name, expected_arity)
                || contains_self_tail_call(cont, syms, func_name, expected_arity)
        }
        CoreExpr::TryCatch { handler, .. } => {
            contains_self_tail_call(handler, syms, func_name, expected_arity)
        }
        _ => false,
    }
}

pub(super) fn lower_tail_expr(
    b: &mut FuncBuilder<'_>,
    expr: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    mut reuse_token: Option<(VReg, usize)>,
) -> Result<(), LowerError> {
    match expr {
        CoreExpr::App { func, args, .. }
            if args.is_empty() && is_caf_reference(b, b.syms.resolve(*func)) =>
        {
            let val = lower_caf_force(b, b.syms.resolve(*func));
            b.set_term(SsaTerm::Return { val });
            Ok(())
        }
        CoreExpr::App {
            func,
            args,
            is_tail: true,
        } if b.catch_stack.is_empty() => {
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut reuse_token, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let func_name = b.syms.resolve(*func);
            if func_name == b.func_name
                && let Some(header) = b.loop_header
                && arg_regs.len() == b.blocks[header].params.len()
            {
                b.set_term(SsaTerm::Br {
                    target: header,
                    args: arg_regs,
                });
                return Ok(());
            }
            b.stats.tail_calls_emitted += 1;
            b.set_term(SsaTerm::TailCall {
                func: func_name.to_owned(),
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail: true,
        } if b.catch_stack.is_empty() => {
            let c_reg = lower_val_expr(b, closure, env, None)?;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut reuse_token, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            b.set_term(SsaTerm::TailApplyClosure {
                closure: c_reg,
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_reg = lower_val_expr(b, cond, env, None)?;
            let then_bb = b.new_block(Vec::new());
            let else_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::CondBr {
                cond: c_reg,
                then_target: then_bb,
                then_args: Vec::new(),
                else_target: else_bb,
                else_args: Vec::new(),
            });
            b.cur_bb = then_bb;
            lower_tail_expr(b, then_br, env, reuse_token)?;
            b.cur_bb = else_bb;
            lower_tail_expr(b, else_br, env, reuse_token)?;
            Ok(())
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let val_tok = take_matching_reuse(&mut reuse_token, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(b.syms.resolve(*name).to_owned(), v_reg);
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let next_env = lower_let_thunk_binding(
                b,
                b.syms.resolve(*name),
                *cycle_mode,
                value,
                env,
                &mut reuse_token,
            )?;
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::LetRec { bindings, body } => {
            let next_env = lower_letrec_bindings(b, bindings, env)?;
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::Assume { body, .. } => lower_tail_expr(b, body, env, reuse_token),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_regs = Vec::with_capacity(params.len());
            let mut j_env = env.clone();
            for p in params {
                let r = b.fresh_vreg();
                j_regs.push(r);
                j_env.insert(b.syms.resolve(*p).to_owned(), r);
            }
            let j_bb = b.new_block(j_regs);
            b.joins.insert(b.syms.resolve(*name).to_owned(), j_bb);
            let saved = b.cur_bb;
            b.cur_bb = j_bb;
            lower_tail_expr(b, body, &j_env, None)?;
            b.cur_bb = saved;
            lower_tail_expr(b, cont, env, reuse_token)
        }
        CoreExpr::Jump { name, args } => {
            let jname = b.syms.resolve(*name);
            let Some(j_bb) = b.joins.get(jname).copied() else {
                return Err(LowerError::new(format!("unknown join point '{jname}'")));
            };
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            b.set_term(SsaTerm::Br {
                target: j_bb,
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s_reg = lower_val_expr(b, scrutinee, env, None)?;
            let tag_reg = b.fresh_vreg();
            b.emit(SsaInst::LoadTag {
                dst: tag_reg,
                src: s_reg,
            });
            let mut cur_bb = b.cur_bb;
            for alt in alts {
                let alt_bb = b.new_block(Vec::new());
                let next_bb = b.new_block(Vec::new());
                let expected_tag = b.fresh_vreg();
                let cond_reg = b.fresh_vreg();
                b.cur_bb = cur_bb;
                b.emit(SsaInst::ConstInt {
                    dst: expected_tag,
                    val: alt.tag as i64,
                });
                b.emit(SsaInst::BinOp {
                    dst: cond_reg,
                    op: PrimOp::Eq,
                    lhs: tag_reg,
                    rhs: expected_tag,
                });
                b.set_term(SsaTerm::CondBr {
                    cond: cond_reg,
                    then_target: alt_bb,
                    then_args: Vec::new(),
                    else_target: next_bb,
                    else_args: Vec::new(),
                });

                b.cur_bb = alt_bb;
                let mut alt_env = env.clone();
                let ctor_fields = b
                    .ctors
                    .get(b.syms.resolve(alt.ctor_name))
                    .map(|c| &c.field_types);
                let loaded_fields: Vec<VReg> = alt
                    .bindings
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, binding)| {
                        let f_reg = b.fresh_vreg();
                        let field_ty = ctor_fields
                            .and_then(|ft| ft.get(idx))
                            .copied()
                            .unwrap_or(ValType::Unknown);
                        b.set_seed_type(f_reg, field_ty);
                        b.emit(SsaInst::LoadField {
                            dst: f_reg,
                            src: s_reg,
                            index: idx,
                        });
                        b.field_from.insert(f_reg, s_reg);
                        let bname = b.syms.resolve(*binding);
                        alt_env.insert(bname.to_owned(), f_reg);
                        occurs_in(b.syms, bname, &alt.body).then_some(f_reg)
                    })
                    .collect();
                let scrut_reused = is_scrutinee_reused(
                    b.syms,
                    s_reg,
                    env,
                    &alt.bindings,
                    &alt.body,
                    &b.forced_from,
                    &b.field_from,
                );
                let reuse = if scrut_reused || alt.tag == crate::mcore::TAG_EVIDENCE_VEC {
                    None
                } else {
                    maybe_emit_reuse(b, s_reg, alt.bindings.len(), &alt.body, &loaded_fields)
                };
                lower_tail_expr(b, &alt.body, &alt_env, reuse)?;
                cur_bb = next_bb;
            }

            b.cur_bb = cur_bb;
            if let Some(def) = default {
                lower_tail_expr(b, def, env, reuse_token)?;
            } else {
                return_placeholder(b);
            }
            Ok(())
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            if !b.exc_expr_may_throw(body, env) {
                return lower_tail_expr(b, body, env, reuse_token);
            }
            let catch_bb = b.new_block(Vec::new());
            b.catch_stack.push(catch_bb);
            let try_val = lower_val_expr(b, body, env, None)?;
            b.catch_stack.pop();
            b.set_term(SsaTerm::Return { val: try_val });

            b.cur_bb = catch_bb;
            let exc_reg = b.fresh_vreg();
            b.emit(SsaInst::ExcTake { dst: exc_reg });
            let mut h_env = env.clone();
            h_env.insert(b.syms.resolve(*catch_var).to_owned(), exc_reg);
            lower_tail_expr(b, handler, &h_env, reuse_token)
        }
        other => {
            let val = lower_val_expr(b, other, env, reuse_token)?;
            b.set_term(SsaTerm::Return { val });
            Ok(())
        }
    }
}

pub(super) fn take_matching_reuse(
    reuse_token: &mut Option<(VReg, usize)>,
    expr: &CoreExpr,
) -> Option<(VReg, usize)> {
    if let Some((_, arity)) = *reuse_token
        && contains_matching_alloc(expr, arity)
    {
        reuse_token.take()
    } else {
        None
    }
}

pub(super) fn is_scrutinee_reused(
    syms: &SymTable,
    s_reg: VReg,
    env: &BTreeMap<String, VReg>,
    bindings: &[SymId],
    body: &CoreExpr,
    forced_from: &BTreeMap<VReg, VReg>,
    _field_from: &BTreeMap<VReg, VReg>,
) -> bool {
    let orig_s_reg = forced_from.get(&s_reg).copied().unwrap_or(s_reg);
    env.iter().any(|(name, &reg)| {
        let orig_reg = forced_from.get(&reg).copied().unwrap_or(reg);
        (reg == s_reg || reg == orig_s_reg || orig_reg == orig_s_reg)
            && !bindings.iter().any(|b| syms.resolve(*b) == name)
            && occurs_in(syms, name, body)
    })
}

pub(super) fn occurs_in(syms: &SymTable, target: &str, expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(n) => syms.resolve(*n) == target,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            occurs_in(syms, target, e)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            occurs_in(syms, target, value)
                || (syms.resolve(*name) != target && occurs_in(syms, target, body))
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            syms.resolve(*name) != target
                && (occurs_in(syms, target, value) || occurs_in(syms, target, body))
        }
        CoreExpr::LetRec { bindings, body } => {
            !bindings.iter().any(|b| syms.resolve(b.name) == target)
                && (bindings.iter().any(|b| occurs_in(syms, target, &b.value))
                    || occurs_in(syms, target, body))
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            (!params.iter().any(|p| syms.resolve(*p) == target) && occurs_in(syms, target, body))
                || occurs_in(syms, target, cont)
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().any(|a| occurs_in(syms, target, a)),
        CoreExpr::CallClosure { closure, args, .. } => {
            occurs_in(syms, target, closure) || args.iter().any(|a| occurs_in(syms, target, a))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            occurs_in(syms, target, cond)
                || occurs_in(syms, target, then_br)
                || occurs_in(syms, target, else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            occurs_in(syms, target, scrutinee)
                || alts.iter().any(|a| {
                    !a.bindings.iter().any(|b| syms.resolve(*b) == target)
                        && occurs_in(syms, target, &a.body)
                })
                || default
                    .as_deref()
                    .is_some_and(|d| occurs_in(syms, target, d))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            occurs_in(syms, target, body)
                || handlers.iter().any(|h| {
                    !h.params.iter().any(|p| syms.resolve(*p) == target)
                        && occurs_in(syms, target, &h.body)
                })
                || ret
                    .as_ref()
                    .is_some_and(|(v, r)| syms.resolve(*v) != target && occurs_in(syms, target, r))
        }
        CoreExpr::Throw(e) => occurs_in(syms, target, e),
        CoreExpr::While { cond, body } => {
            occurs_in(syms, target, cond) || occurs_in(syms, target, body)
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            occurs_in(syms, target, body)
                || (syms.resolve(*catch_var) != target && occurs_in(syms, target, handler))
        }
        _ => false,
    }
}

pub(super) fn try_lower_cyclic_thunk(
    b: &mut FuncBuilder<'_>,
    name: &str,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
) -> Result<Option<BTreeMap<String, VReg>>, LowerError> {
    let (exprs, base_offset, is_con, tag, ctor_name, func_name) = match value {
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => (
            fields.as_slice(),
            16usize,
            true,
            *tag,
            b.syms.resolve(*ctor_name),
            "",
        ),
        CoreExpr::Closure { func, captures } => (
            captures.as_slice(),
            32usize,
            false,
            0,
            "",
            b.syms.resolve(*func),
        ),
        _ => return Ok(None),
    };

    let zero = b.fresh_vreg();
    b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
    let cell = b.fresh_vreg();
    b.set_seed_type(cell, ValType::HeapPtr);
    let placeholders = vec![zero; exprs.len()];
    if is_con {
        if let Some(info) = b.ctors.get(ctor_name) {
            b.alloc_ctor_fields.insert(cell, info.field_types.clone());
        }
        b.emit(SsaInst::AllocCon {
            dst: cell,
            tag,
            fields: placeholders,
            is_local: false,
        });
    } else {
        b.emit(SsaInst::MakeClosure {
            dst: cell,
            func: func_name.to_owned(),
            captures: placeholders,
        });
    }
    b.emit_recursive_cell(cell);

    let mut next_env = env.clone();
    next_env.insert(name.to_owned(), cell);
    for (idx, expr) in exprs.iter().enumerate() {
        let reg = lower_val_expr(b, expr, &next_env, None)?;
        b.emit(SsaInst::StoreField {
            obj: cell,
            byte_offset: base_offset + idx * 8,
            val: reg,
        });
    }
    Ok(Some(next_env))
}

pub(super) use crate::mcore::expr_result_val_type;

pub(super) fn con_fields_safe_for_direct_patch(
    syms: &SymTable,
    fields: &[CoreExpr],
    group_names: &BTreeSet<&str>,
) -> bool {
    fn check(syms: &SymTable, e: &CoreExpr, group_names: &BTreeSet<&str>) -> bool {
        match e {
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::Closure { .. } => true,
            CoreExpr::MakeCon { fields, .. } => fields.iter().all(|f| check(syms, f, group_names)),
            CoreExpr::Assume { body, .. } => check(syms, body, group_names),
            _ => !group_names.iter().any(|n| occurs_in(syms, n, e)),
        }
    }
    fields.iter().all(|f| check(syms, f, group_names))
}

pub(super) fn is_direct_whnf_non_computed(syms: &SymTable, expr: &CoreExpr) -> bool {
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
        | CoreExpr::Closure { .. } => true,
        CoreExpr::MakeCon { fields, .. } => {
            con_fields_safe_for_direct_patch(syms, fields, &BTreeSet::new())
                && fields.iter().all(|f| is_direct_whnf_non_computed(syms, f))
        }
        CoreExpr::Assume { body, .. } => is_direct_whnf_non_computed(syms, body),
        _ => false,
    }
}

pub(super) fn thunk_result_traced(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::BoolLit(_) | CoreExpr::UnitLit | CoreExpr::Erased => false,
        CoreExpr::IntLit(n) => ((n << 1) >> 1) != *n,
        CoreExpr::FloatLit(_) => true,
        CoreExpr::Prim { op, .. } => !matches!(
            op,
            crate::mcore::PrimOp::Eq
                | crate::mcore::PrimOp::Ne
                | crate::mcore::PrimOp::Lt
                | crate::mcore::PrimOp::Le
                | crate::mcore::PrimOp::Gt
                | crate::mcore::PrimOp::Ge
                | crate::mcore::PrimOp::StrEq
                | crate::mcore::PrimOp::ULt
                | crate::mcore::PrimOp::ULe
                | crate::mcore::PrimOp::UGt
                | crate::mcore::PrimOp::UGe
                | crate::mcore::PrimOp::FEq
                | crate::mcore::PrimOp::FNe
                | crate::mcore::PrimOp::FLt
                | crate::mcore::PrimOp::FLe
                | crate::mcore::PrimOp::FGt
                | crate::mcore::PrimOp::FGe
                | crate::mcore::PrimOp::StrLen
                | crate::mcore::PrimOp::StrByteAt
                | crate::mcore::PrimOp::ArrayLen
        ),
        CoreExpr::Assume { body, .. }
        | CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. } => thunk_result_traced(body),
        _ => expr_result_val_type(expr).may_be_heap_ptr(),
    }
}

pub(super) fn outline_blackhole_thunk(
    b: &mut FuncBuilder<'_>,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    extra_names: &BTreeSet<&str>,
    origin: Option<crate::mcore::OriginId>,
) -> (String, Vec<String>, Vec<VReg>) {
    let mut fv = BTreeSet::new();
    crate::mcore::collect_free_vars(value, &mut fv);
    let mut cap_names = Vec::new();
    let mut cap_regs = Vec::new();
    let mut captures = Vec::new();
    let mut cap_exc_facts = Vec::new();
    let mut fv_ids: Vec<SymId> = fv.into_iter().collect();
    fv_ids.sort_by_key(|&id| b.syms.resolve(id));
    for name_id in fv_ids {
        let name = b.syms.resolve(name_id).to_owned();
        if let Some(&reg) = env.get(&name) {
            let raw_ty = b
                .seed_vreg_types
                .get(reg)
                .and_then(|t| *t)
                .unwrap_or(ValType::Unknown);
            let cap_ty = if is_raw_val_type(raw_ty) {
                ValType::Unknown
            } else {
                raw_ty
            };
            cap_names.push(name.clone());
            cap_regs.push(reg);
            captures.push((name, cap_ty));
            cap_exc_facts.push(b.exc_fact(reg).clone());
        } else if extra_names.contains(name.as_str()) {
            cap_names.push(name.clone());
            captures.push((name, ValType::HeapPtr));
            cap_exc_facts.push(LocalExcFact::unknown());
        }
    }
    let fn_name = loop {
        let cand = format!("__mimoid_thunk_{}", *b.thunk_counter);
        *b.thunk_counter += 1;
        if b.existing_fn_names.get(&cand).is_none() {
            b.existing_fn_names.intern(&cand);
            break cand;
        }
    };
    b.lifted_thunks.push(LiftedThunk {
        func: CoreFunc {
            name: fn_name.clone(),
            is_pub: false,
            params: vec!["__thunk_self".to_owned()],
            param_types: vec![ValType::HeapPtr],
            ret_type: expr_result_val_type(value),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: crate::frontend_ir::InlineHint::None,
            purity: crate::mcore::infer_expr_purity(value),
            body: value.clone(),
        },
        captures,
        cap_exc_facts,
        parent_is_reachable: b.is_reachable_func,
        parent_in_checked_context: b.in_checked_context,
        origin,
    });
    (fn_name, cap_names, cap_regs)
}

/// True when a zero-argument reference to `name` reads the CAF cell instead of calling (ADR 0162).
/// The CAF entry `__mimoid_caf_{name}` itself still calls `name`.
fn is_caf_reference(b: &FuncBuilder<'_>, name: &str) -> bool {
    b.fn_env.is_caf(name)
        && b.func_name
            .strip_prefix(CAF_ENTRY_PREFIX)
            .is_none_or(|caf| caf != name)
}

/// Lowers a CAF reference to `CafRef` + `Force` (ADR 0162).
fn lower_caf_force(b: &mut FuncBuilder<'_>, name: &str) -> VReg {
    let cell = b.fresh_vreg();
    b.set_seed_type(cell, ValType::HeapPtr);
    b.emit(SsaInst::CafRef {
        dst: cell,
        caf: name.to_owned(),
    });
    let dst = b.fresh_vreg();
    b.emit(SsaInst::Force { dst, src: cell });
    b.forced_from.insert(dst, cell);
    if (b.in_checked_context && b.fn_env.safepoints) || b.exc_should_check_func(name) {
        emit_exc_unwind_check(b);
    }
    dst
}

pub(super) fn emit_alloc_blackhole_thunk(
    b: &mut FuncBuilder<'_>,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    immortal: bool,
    origin: Option<crate::mcore::OriginId>,
) -> VReg {
    let (val_throws, val_fact) = b.exc_expr_may_throw_and_fact(value, env);
    let empty_extra = BTreeSet::new();
    let (fn_name, _cap_names, cap_regs) =
        outline_blackhole_thunk(b, value, env, &empty_extra, origin);
    let thunk_reg = b.fresh_vreg();
    b.set_seed_type(thunk_reg, ValType::HeapPtr);
    if !b.fn_env.safepoints && !val_throws {
        b.set_exc_fact(
            thunk_reg,
            LocalExcFact::non_throwing_thunk(val_fact.closure_target),
        );
    }
    b.emit(SsaInst::AllocThunk {
        dst: thunk_reg,
        func: fn_name,
        captures: cap_regs,
        result_traced: thunk_result_traced(value),
    });
    if immortal {
        b.emit(SsaInst::MakeImmortal { obj: thunk_reg });
    }
    thunk_reg
}

pub(super) fn lower_let_thunk_binding(
    b: &mut FuncBuilder<'_>,
    name: &str,
    cycle_mode: crate::mcore::CycleMode,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    reuse_token: &mut Option<(VReg, usize)>,
) -> Result<BTreeMap<String, VReg>, LowerError> {
    if occurs_in(b.syms, name, value) {
        if let Some(next_env) = try_lower_cyclic_thunk(b, name, value, env)? {
            return Ok(next_env);
        }
        if cycle_mode == crate::mcore::CycleMode::StrictCycleError {
            return Err(LowerError::new(format!(
                "unbound variable '{name}' in cyclic binding"
            )));
        }
        let zero = b.fresh_vreg();
        b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
        let thunk_cell = b.fresh_vreg();
        b.set_seed_type(thunk_cell, ValType::HeapPtr);
        let mut next_env = env.clone();
        next_env.insert(name.to_owned(), thunk_cell);
        let empty_extra = BTreeSet::new();
        let (fn_name, _cap_names, cap_regs) =
            outline_blackhole_thunk(b, value, &next_env, &empty_extra, cycle_mode.origin());
        let placeholders = vec![zero; cap_regs.len()];
        b.emit(SsaInst::AllocThunk {
            dst: thunk_cell,
            func: fn_name,
            captures: placeholders,
            result_traced: thunk_result_traced(value),
        });
        b.emit_recursive_cell(thunk_cell);
        for (idx, reg) in cap_regs.into_iter().enumerate() {
            b.emit(SsaInst::StoreField {
                obj: thunk_cell,
                byte_offset: 24 + idx * 8,
                val: reg,
            });
        }
        return Ok(next_env);
    }

    if cycle_mode.is_blackhole() && !is_direct_whnf_non_computed(b.syms, value) {
        let thunk_reg = emit_alloc_blackhole_thunk(b, value, env, false, cycle_mode.origin());
        let mut next_env = env.clone();
        next_env.insert(name.to_owned(), thunk_reg);
        return Ok(next_env);
    }

    let val_tok = take_matching_reuse(reuse_token, value);
    let v_reg = lower_val_expr(b, value, env, val_tok)?;
    let mut next_env = env.clone();
    next_env.insert(name.to_owned(), v_reg);
    Ok(next_env)
}

pub(super) fn lower_letrec_bindings(
    b: &mut FuncBuilder<'_>,
    bindings: &[crate::mcore::CoreRecBinding],
    env: &BTreeMap<String, VReg>,
) -> Result<BTreeMap<String, VReg>, LowerError> {
    if bindings.is_empty() {
        return Ok(env.clone());
    }
    let mut name_to_idx = BTreeMap::new();
    for (idx, bind) in bindings.iter().enumerate() {
        let bname = b.syms.resolve(bind.name);
        if bname.is_empty() {
            return Err(LowerError::new("empty binding name in LetRec"));
        }
        if name_to_idx.insert(bname, idx).is_some() {
            return Err(LowerError::new(format!(
                "duplicate binding '{}' in LetRec",
                bname
            )));
        }
    }
    let mut adj = vec![Vec::new(); bindings.len()];
    let mut fvs = Vec::with_capacity(bindings.len());
    for (idx, bind) in bindings.iter().enumerate() {
        let mut fv = BTreeSet::new();
        crate::mcore::collect_free_vars(&bind.value, &mut fv);
        for v in &fv {
            if let Some(&dep) = name_to_idx.get(b.syms.resolve(*v)) {
                adj[idx].push(dep);
            }
        }
        fvs.push(fv);
    }

    let sccs = tarjan_sccs(&adj);
    let mut cur_env = env.clone();

    for scc in sccs {
        let is_cyclic = scc.len() > 1 || adj[scc[0]].contains(&scc[0]);
        if !is_cyclic {
            let bind = &bindings[scc[0]];
            let mut no_reuse = None;
            cur_env = lower_let_thunk_binding(
                b,
                b.syms.resolve(bind.name),
                bind.cycle_mode,
                &bind.value,
                &cur_env,
                &mut no_reuse,
            )?;
            continue;
        }

        let scc_names: BTreeSet<&str> = scc
            .iter()
            .map(|&i| b.syms.resolve(bindings[i].name))
            .collect();
        enum PatchSlot<'a> {
            Con {
                cell: VReg,
                fields: &'a [CoreExpr],
            },
            Closure {
                cell: VReg,
                captures: &'a [CoreExpr],
            },
            Thunk {
                cell: VReg,
                cap_names: Vec<String>,
            },
        }
        let zero = b.fresh_vreg();
        b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
        let mut slots = Vec::with_capacity(scc.len());

        for &idx in &scc {
            let bind = &bindings[idx];
            let bname = b.syms.resolve(bind.name).to_owned();
            match &bind.value {
                CoreExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } if con_fields_safe_for_direct_patch(b.syms, fields, &scc_names) => {
                    let cell = b.fresh_vreg();
                    b.set_seed_type(cell, ValType::HeapPtr);
                    b.set_exc_fact(cell, LocalExcFact::whnf());
                    if let Some(info) = b.ctors.get(b.syms.resolve(*ctor_name)) {
                        b.alloc_ctor_fields.insert(cell, info.field_types.clone());
                    }
                    b.emit(SsaInst::AllocCon {
                        dst: cell,
                        tag: *tag,
                        fields: vec![zero; fields.len()],
                        is_local: false,
                    });
                    b.emit_recursive_cell(cell);
                    cur_env.insert(bname, cell);
                    slots.push(PatchSlot::Con { cell, fields });
                }
                CoreExpr::Closure { func, captures } => {
                    let fname = b.syms.resolve(*func).to_owned();
                    let cell = b.fresh_vreg();
                    b.set_seed_type(cell, ValType::HeapPtr);
                    b.set_exc_fact(cell, LocalExcFact::closure(fname.clone()));
                    b.emit(SsaInst::MakeClosure {
                        dst: cell,
                        func: fname,
                        captures: vec![zero; captures.len()],
                    });
                    b.emit_recursive_cell(cell);
                    cur_env.insert(bname, cell);
                    slots.push(PatchSlot::Closure { cell, captures });
                }
                other => {
                    if bind.cycle_mode == crate::mcore::CycleMode::StrictCycleError {
                        return Err(LowerError::new(format!(
                            "unbound variable '{}' in strict cyclic LetRec",
                            bname
                        )));
                    }
                    let cell = b.fresh_vreg();
                    b.set_seed_type(cell, ValType::HeapPtr);
                    let (fn_name, cap_names, _cap_regs) = outline_blackhole_thunk(
                        b,
                        other,
                        &cur_env,
                        &scc_names,
                        bind.cycle_mode.origin(),
                    );
                    b.emit(SsaInst::AllocThunk {
                        dst: cell,
                        func: fn_name,
                        captures: vec![zero; cap_names.len()],
                        result_traced: thunk_result_traced(other),
                    });
                    b.emit_recursive_cell(cell);
                    cur_env.insert(bname, cell);
                    slots.push(PatchSlot::Thunk { cell, cap_names });
                }
            }
        }

        for slot in slots {
            match slot {
                PatchSlot::Con { cell, fields } => {
                    for (fidx, fexpr) in fields.iter().enumerate() {
                        let reg = lower_val_expr(b, fexpr, &cur_env, None)?;
                        b.emit(SsaInst::StoreField {
                            obj: cell,
                            byte_offset: 16 + fidx * 8,
                            val: reg,
                        });
                    }
                }
                PatchSlot::Closure { cell, captures } => {
                    for (cidx, cexpr) in captures.iter().enumerate() {
                        let reg = lower_val_expr(b, cexpr, &cur_env, None)?;
                        b.emit(SsaInst::StoreField {
                            obj: cell,
                            byte_offset: 32 + cidx * 8,
                            val: reg,
                        });
                    }
                }
                PatchSlot::Thunk { cell, cap_names } => {
                    for (cidx, cname) in cap_names.iter().enumerate() {
                        let reg = cur_env[cname];
                        b.emit(SsaInst::StoreField {
                            obj: cell,
                            byte_offset: 24 + cidx * 8,
                            val: reg,
                        });
                    }
                }
            }
        }
    }

    Ok(cur_env)
}

pub(super) fn maybe_emit_reuse(
    b: &mut FuncBuilder<'_>,
    scrut_reg: VReg,
    arity: usize,
    body: &CoreExpr,
    dups: &[VReg],
) -> Option<(VReg, usize)> {
    if arity > 0 && contains_matching_alloc(body, arity) {
        let tok = b.fresh_vreg();
        b.emit(SsaInst::DropReuse {
            dst_token: tok,
            src: scrut_reg,
            arity,
        });
        if !dups.is_empty() {
            let zero = b.fresh_vreg();
            let is_shared = b.fresh_vreg();
            b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
            b.emit(SsaInst::BinOp {
                dst: is_shared,
                op: PrimOp::Eq,
                lhs: tok,
                rhs: zero,
            });
            let dup_bb = b.new_block(Vec::new());
            let cont_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::CondBr {
                cond: is_shared,
                then_target: dup_bb,
                then_args: Vec::new(),
                else_target: cont_bb,
                else_args: Vec::new(),
            });
            b.cur_bb = dup_bb;
            for &f_reg in dups {
                b.emit(SsaInst::Dup { src: f_reg });
            }
            b.set_term(SsaTerm::Br {
                target: cont_bb,
                args: Vec::new(),
            });
            b.cur_bb = cont_bb;
        }
        Some((tok, arity))
    } else {
        None
    }
}

pub(super) fn contains_matching_alloc(expr: &CoreExpr, arity: usize) -> bool {
    match expr {
        CoreExpr::MakeCon { fields, .. } => fields.len() <= arity && !fields.is_empty(),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_matching_alloc(value, arity) || contains_matching_alloc(body, arity)
        }
        CoreExpr::Force(inner) | CoreExpr::Assume { body: inner, .. } => {
            contains_matching_alloc(inner, arity)
        }
        CoreExpr::If {
            then_br, else_br, ..
        } => contains_matching_alloc(then_br, arity) || contains_matching_alloc(else_br, arity),
        CoreExpr::App { args, .. } | CoreExpr::CallClosure { args, .. } => {
            args.iter().any(|a| contains_matching_alloc(a, arity))
        }
        _ => false,
    }
}

pub(super) fn lower_val_expr(
    b: &mut FuncBuilder<'_>,
    expr: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    reuse_token: Option<(VReg, usize)>,
) -> Result<VReg, LowerError> {
    match expr {
        CoreExpr::Var(name_id) => {
            let name = b.syms.resolve(*name_id);
            if let Some(&r) = env.get(name) {
                Ok(r)
            } else if is_caf_reference(b, name) {
                Ok(lower_caf_force(b, name))
            } else if b.fn_env.is_zero_arity(name) {
                let dst = b.fresh_vreg();
                b.emit(SsaInst::Call {
                    dst,
                    func: name.to_owned(),
                    args: Vec::new(),
                });
                if b.exc_should_check_func(name) {
                    emit_exc_unwind_check(b);
                }
                Ok(dst)
            } else if b.fn_env.arity(name).is_some_and(|a| a > 0) {
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::closure(name.to_owned()));
                b.emit(SsaInst::MakeClosure {
                    dst,
                    func: name.to_owned(),
                    captures: Vec::new(),
                });
                Ok(dst)
            } else {
                Err(LowerError::new(format!("unbound variable '{name}'")))
            }
        }
        CoreExpr::IntLit(v) => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstInt { dst, val: *v });
            Ok(dst)
        }
        CoreExpr::BoolLit(v) => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstBool { dst, val: *v });
            Ok(dst)
        }
        CoreExpr::StrLit(s) => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstStr {
                dst,
                text: s.clone(),
            });
            Ok(dst)
        }
        CoreExpr::HostOpaqueLit { type_tag, handle } => {
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::HostOpaque);
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::HostOpaqueLit {
                dst,
                type_tag: type_tag.clone(),
                handle: *handle,
            });
            Ok(dst)
        }
        CoreExpr::BigIntLit { neg, words } => {
            if words.len() > MAX_EXACT_INT_WORDS {
                return Err(LowerError::new(format!(
                    "BigIntLit words length {} exceeds MAX_EXACT_INT_WORDS ({MAX_EXACT_INT_WORDS})",
                    words.len()
                )));
            }
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::SmallInt);
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::BigIntLit {
                dst,
                neg: *neg,
                words: words.clone(),
            });
            Ok(dst)
        }
        CoreExpr::FloatLit(bits) => {
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::Float64);
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstFloat { dst, bits: *bits });
            Ok(dst)
        }
        CoreExpr::UnitLit | CoreExpr::Erased => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstInt { dst, val: 0 });
            Ok(dst)
        }
        CoreExpr::Force(inner) => {
            let src = lower_val_expr(b, inner, env, reuse_token)?;
            let src_fact = b.exc_fact(src).clone();
            let may_throw = b.exc_force_may_throw(src);
            let dst = b.fresh_vreg();
            let dst_fact = if let Some(target) = src_fact.closure_target {
                LocalExcFact::closure(target)
            } else if src_fact.whnf {
                LocalExcFact::whnf()
            } else {
                LocalExcFact::unknown()
            };
            b.set_exc_fact(dst, dst_fact);
            b.emit(SsaInst::Force { dst, src });
            let root = b.forced_from.get(&src).copied().unwrap_or(src);
            b.forced_from.insert(dst, root);
            if may_throw {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::Assume { body: inner, .. } => lower_val_expr(b, inner, env, reuse_token),
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let mut rt = reuse_token;
            let val_tok = take_matching_reuse(&mut rt, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(b.syms.resolve(*name).to_owned(), v_reg);
            lower_val_expr(b, body, &next_env, rt)
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let mut rt = reuse_token;
            let next_env = lower_let_thunk_binding(
                b,
                b.syms.resolve(*name),
                *cycle_mode,
                value,
                env,
                &mut rt,
            )?;
            lower_val_expr(b, body, &next_env, rt)
        }
        CoreExpr::LetRec { bindings, body } => {
            let next_env = lower_letrec_bindings(b, bindings, env)?;
            lower_val_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::Prim { op, args } => {
            if matches!(
                op,
                PrimOp::Neg
                    | PrimOp::BitNot
                    | PrimOp::FNeg
                    | PrimOp::FSqrt
                    | PrimOp::FAbs
                    | PrimOp::IntToFloat
                    | PrimOp::FloatToInt
                    | PrimOp::FRound32
                    | PrimOp::FloatToBits
                    | PrimOp::BitsToFloat
                    | PrimOp::StrLen
                    | PrimOp::CharToStr
                    | PrimOp::IntToStr
                    | PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::ArrayLen
                    | PrimOp::ArrayUnshare
                    | PrimOp::BytesNew
                    | PrimOp::BytesLen
                    | PrimOp::ExactIsSmall
                    | PrimOp::ExactSmallVal
                    | PrimOp::ExactFromSmall
                    | PrimOp::ClosureArity
                    | PrimOp::ExactLen
                    | PrimOp::ExactNeg
                    | PrimOp::ExactNew
                    | PrimOp::ExactIsNull
                    | PrimOp::ExactFailed
            ) {
                if args.len() != 1 {
                    return Err(LowerError::new("unary prim expects 1 arg"));
                }
                let a = lower_val_expr(b, &args[0], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::UnOp {
                    dst,
                    op: *op,
                    arg: a,
                });
                return Ok(dst);
            }
            if *op == PrimOp::BytesCopy {
                if args.len() != 5 {
                    return Err(LowerError::new("BytesCopy expects 5 args"));
                }
                let dst_bytes = lower_val_expr(b, &args[0], env, None)?;
                let dst_off = lower_val_expr(b, &args[1], env, None)?;
                let src_bytes = lower_val_expr(b, &args[2], env, None)?;
                let src_off = lower_val_expr(b, &args[3], env, None)?;
                let len = lower_val_expr(b, &args[4], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::BytesCopy {
                    dst,
                    dst_bytes,
                    dst_off,
                    src_bytes,
                    src_off,
                    len,
                });
                return Ok(dst);
            }
            if *op == PrimOp::BytesFill {
                if args.len() != 4 {
                    return Err(LowerError::new("BytesFill expects 4 args"));
                }
                let dst_bytes = lower_val_expr(b, &args[0], env, None)?;
                let off = lower_val_expr(b, &args[1], env, None)?;
                let len = lower_val_expr(b, &args[2], env, None)?;
                let byte_val = lower_val_expr(b, &args[3], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::BytesFill {
                    dst,
                    dst_bytes,
                    off,
                    len,
                    byte_val,
                });
                return Ok(dst);
            }
            if matches!(
                op,
                PrimOp::StrSlice
                    | PrimOp::ArraySet
                    | PrimOp::BytesSet
                    | PrimOp::BytesSetU32
                    | PrimOp::ExactSetWord
                    | PrimOp::ExactFinish
            ) {
                if args.len() != 3 {
                    return Err(LowerError::new("ternary prim expects 3 args"));
                }
                let arg0 = lower_val_expr(b, &args[0], env, None)?;
                let arg1 = lower_val_expr(b, &args[1], env, None)?;
                let arg2 = lower_val_expr(b, &args[2], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::TriOp {
                    dst,
                    op: *op,
                    arg0,
                    arg1,
                    arg2,
                });
                return Ok(dst);
            }
            if args.len() != 2 {
                return Err(LowerError::new("binary prim expects 2 args"));
            }
            let lhs = lower_val_expr(b, &args[0], env, None)?;
            let rhs = lower_val_expr(b, &args[1], env, None)?;
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::BinOp {
                dst,
                op: *op,
                lhs,
                rhs,
            });
            Ok(dst)
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            let mut fregs = Vec::with_capacity(fields.len());
            for f in fields {
                fregs.push(lower_val_expr(b, f, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            if let Some(info) = b.ctors.get(b.syms.resolve(*ctor_name)) {
                b.alloc_ctor_fields.insert(dst, info.field_types.clone());
            }
            if let Some((tok, max_arity)) = reuse_token
                && fregs.len() <= max_arity
                && !fregs.is_empty()
            {
                b.stats.reuse_allocs += 1;
                b.emit(SsaInst::AllocReuse {
                    dst,
                    token: tok,
                    tag: *tag,
                    fields: fregs,
                    guaranteed_unique: false,
                });
                return Ok(dst);
            }
            b.emit(SsaInst::AllocCon {
                dst,
                tag: *tag,
                fields: fregs,
                is_local: false,
            });
            Ok(dst)
        }
        CoreExpr::App { func, args, .. }
            if args.is_empty() && is_caf_reference(b, b.syms.resolve(*func)) =>
        {
            Ok(lower_caf_force(b, b.syms.resolve(*func)))
        }
        CoreExpr::App { func, args, .. } => {
            let mut rt = reuse_token;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut rt, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let func_name = b.syms.resolve(*func);
            let dst = b.fresh_vreg();
            b.emit(SsaInst::Call {
                dst,
                func: func_name.to_owned(),
                args: arg_regs,
            });
            if b.exc_should_check_func(func_name) {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::BuiltinCall { name, args } => {
            let name = b.syms.resolve(*name).to_owned();
            let is_library_failure =
                name == HEAP_LIMIT_BUILTIN && b.func_name.starts_with(EXACT_PREFIX);
            if !is_backend_builtin(&name, args.len())
                && exact_builtin(&name, args.len()).is_none()
                && !is_library_failure
            {
                return Err(LowerError::new(format!(
                    "unknown builtin '{name}' with {} argument(s)",
                    args.len()
                )));
            }
            let failure = match name.as_str() {
                MATCH_FAIL_BUILTIN => Some(RuntimeFailure::MatchFail),
                ASSUME_FAIL_BUILTIN => Some(RuntimeFailure::AssumeFail),
                NUMERIC_OVERFLOW_BUILTIN => Some(RuntimeFailure::NumericOverflow),
                DIVISION_BY_ZERO_BUILTIN => Some(RuntimeFailure::DivisionByZero),
                INTEGER_OUT_OF_RANGE_BUILTIN => Some(RuntimeFailure::IntegerOutOfRange),
                FIXED_WIDTH_OVERFLOW_BUILTIN => Some(RuntimeFailure::FixedWidthOverflow),
                INVALID_CHAR_BUILTIN => Some(RuntimeFailure::InvalidChar),
                HEAP_LIMIT_BUILTIN => Some(RuntimeFailure::HeapLimit),
                UNSUPPORTED_BUILTIN => Some(RuntimeFailure::Unsupported),
                _ => None,
            };
            if let Some(code) = failure {
                // Stop here; the rest of the expression lands in an unreachable block, as for
                // `Throw` (root ADR 0163).
                b.set_term(SsaTerm::RuntimeFail { code });
                let dead_bb = b.new_block(Vec::new());
                b.cur_bb = dead_bb;
                return Ok(b.fresh_vreg());
            }
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            let dst = b.fresh_vreg();
            let may_throw = name != REINTERPRET_BUILTIN;
            b.emit(SsaInst::Builtin {
                dst,
                name,
                args: arg_regs,
            });
            if may_throw && b.in_checked_context {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::Closure { func, captures } => {
            let mut cap_regs = Vec::with_capacity(captures.len());
            for c in captures {
                cap_regs.push(lower_val_expr(b, c, env, None)?);
            }
            let func_name = b.syms.resolve(*func).to_owned();
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::closure(func_name.clone()));
            b.emit(SsaInst::MakeClosure {
                dst,
                func: func_name,
                captures: cap_regs,
            });
            Ok(dst)
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut rt = reuse_token;
            let c_reg = lower_val_expr(b, closure, env, None)?;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut rt, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ApplyClosure {
                dst,
                closure: c_reg,
                args: arg_regs,
            });
            if b.exc_call_closure_may_throw(c_reg) {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_reg = lower_val_expr(b, cond, env, None)?;
            let res_reg = b.fresh_vreg();
            let then_bb = b.new_block(Vec::new());
            let else_bb = b.new_block(Vec::new());
            let join_bb = b.new_block(vec![res_reg]);

            b.set_term(SsaTerm::CondBr {
                cond: c_reg,
                then_target: then_bb,
                then_args: Vec::new(),
                else_target: else_bb,
                else_args: Vec::new(),
            });

            b.cur_bb = then_bb;
            let t_reg = lower_val_expr(b, then_br, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![t_reg],
            });

            b.cur_bb = else_bb;
            let e_reg = lower_val_expr(b, else_br, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![e_reg],
            });

            let merged = b.exc_fact(t_reg).merge(b.exc_fact(e_reg));
            b.set_exc_fact(res_reg, merged);
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s_reg = lower_val_expr(b, scrutinee, env, None)?;
            let tag_reg = b.fresh_vreg();
            b.emit(SsaInst::LoadTag {
                dst: tag_reg,
                src: s_reg,
            });
            let res_reg = b.fresh_vreg();
            let join_bb = b.new_block(vec![res_reg]);
            let mut cur_bb = b.cur_bb;

            let mut merged_fact: Option<LocalExcFact> = None;
            for alt in alts {
                let alt_bb = b.new_block(Vec::new());
                let next_bb = b.new_block(Vec::new());
                let expected_tag = b.fresh_vreg();
                let cond_reg = b.fresh_vreg();
                b.cur_bb = cur_bb;
                b.emit(SsaInst::ConstInt {
                    dst: expected_tag,
                    val: alt.tag as i64,
                });
                b.emit(SsaInst::BinOp {
                    dst: cond_reg,
                    op: PrimOp::Eq,
                    lhs: tag_reg,
                    rhs: expected_tag,
                });
                b.set_term(SsaTerm::CondBr {
                    cond: cond_reg,
                    then_target: alt_bb,
                    then_args: Vec::new(),
                    else_target: next_bb,
                    else_args: Vec::new(),
                });

                b.cur_bb = alt_bb;
                let mut alt_env = env.clone();
                let ctor_fields = b
                    .ctors
                    .get(b.syms.resolve(alt.ctor_name))
                    .map(|c| &c.field_types);
                let loaded_fields: Vec<VReg> = alt
                    .bindings
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, binding)| {
                        let f_reg = b.fresh_vreg();
                        let field_ty = ctor_fields
                            .and_then(|ft| ft.get(idx))
                            .copied()
                            .unwrap_or(ValType::Unknown);
                        b.set_seed_type(f_reg, field_ty);
                        b.emit(SsaInst::LoadField {
                            dst: f_reg,
                            src: s_reg,
                            index: idx,
                        });
                        b.field_from.insert(f_reg, s_reg);
                        let bname = b.syms.resolve(*binding);
                        alt_env.insert(bname.to_owned(), f_reg);
                        occurs_in(b.syms, bname, &alt.body).then_some(f_reg)
                    })
                    .collect();
                let scrut_reused = is_scrutinee_reused(
                    b.syms,
                    s_reg,
                    env,
                    &alt.bindings,
                    &alt.body,
                    &b.forced_from,
                    &b.field_from,
                );
                let reuse = if scrut_reused || alt.tag == crate::mcore::TAG_EVIDENCE_VEC {
                    None
                } else {
                    maybe_emit_reuse(b, s_reg, alt.bindings.len(), &alt.body, &loaded_fields)
                };
                let val = lower_val_expr(b, &alt.body, &alt_env, reuse)?;
                let v_fact = b.exc_fact(val).clone();
                merged_fact = Some(match merged_fact {
                    Some(m) => m.merge(&v_fact),
                    None => v_fact,
                });
                b.set_term(SsaTerm::Br {
                    target: join_bb,
                    args: vec![val],
                });
                cur_bb = next_bb;
            }

            b.cur_bb = cur_bb;
            let def_val = if let Some(d) = default {
                lower_val_expr(b, d, env, reuse_token)?
            } else {
                let z = b.fresh_vreg();
                b.set_exc_fact(z, LocalExcFact::whnf());
                b.emit(SsaInst::ConstInt { dst: z, val: 0 });
                z
            };
            let d_fact = b.exc_fact(def_val).clone();
            merged_fact = Some(match merged_fact {
                Some(m) => m.merge(&d_fact),
                None => d_fact,
            });
            b.set_exc_fact(res_reg, merged_fact.unwrap_or_else(LocalExcFact::unknown));
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![def_val],
            });
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_regs = Vec::with_capacity(params.len());
            let mut j_env = env.clone();
            for p in params {
                let r = b.fresh_vreg();
                j_regs.push(r);
                j_env.insert(b.syms.resolve(*p).to_owned(), r);
            }
            let j_bb = b.new_block(j_regs);
            let res_reg = b.fresh_vreg();
            let after_bb = b.new_block(vec![res_reg]);
            b.joins.insert(b.syms.resolve(*name).to_owned(), j_bb);

            let saved = b.cur_bb;
            b.cur_bb = j_bb;
            let j_val = lower_val_expr(b, body, &j_env, None)?;
            b.set_term(SsaTerm::Br {
                target: after_bb,
                args: vec![j_val],
            });

            b.cur_bb = saved;
            let c_val = lower_val_expr(b, cont, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: after_bb,
                args: vec![c_val],
            });

            b.cur_bb = after_bb;
            Ok(res_reg)
        }
        CoreExpr::Jump { name, args } => {
            let jname = b.syms.resolve(*name);
            let Some(j_bb) = b.joins.get(jname).copied() else {
                return Err(LowerError::new(format!("unknown join point '{jname}'")));
            };
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            b.set_term(SsaTerm::Br {
                target: j_bb,
                args: arg_regs,
            });
            let dead_bb = b.new_block(Vec::new());
            b.cur_bb = dead_bb;
            Ok(b.fresh_vreg())
        }
        CoreExpr::HostCall { eff, op, args } => {
            let eff_name = eff.map(|id| b.syms.resolve(id));
            let op_name = b.syms.resolve(*op);
            let decl = find_host_effect(b.host_effects, eff_name, op_name).ok_or_else(|| {
                LowerError::new(format!(
                    "undeclared host effect operation '{op_name}' in '{}'",
                    b.func_name
                ))
            })?;
            if args.len() != decl.params.len() {
                return Err(LowerError::new(format!(
                    "host effect '{op_name}' expected {} argument(s), got {}",
                    decl.params.len(),
                    args.len()
                )));
            }
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, decl.ret);
            b.emit(SsaInst::HostCall {
                dst,
                eff: decl.eff.clone(),
                op: decl.op.clone(),
                import_module: decl.import_module.clone(),
                import_name: decl.import_name.clone(),
                args: arg_regs,
                arg_types: decl.params.clone(),
                ret_type: decl.ret,
                purity: decl.purity,
                metered: decl.metered,
            });
            if b.in_checked_context {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::Perform { op, .. } => Err(LowerError::new(format!(
            "unhandled algebraic effect operation '{}' in '{}'",
            b.syms.resolve(*op),
            b.func_name
        ))),
        CoreExpr::Handle { .. } | CoreExpr::Resume(_) => Err(LowerError::new(
            "unlowered algebraic effect handle/resume reached mSSA",
        )),
        CoreExpr::MakeEffectWitness { .. } => Err(LowerError::new(
            "unlowered algebraic effect witness reached mSSA",
        )),
        CoreExpr::While { cond, body } => {
            let hdr_bb = b.new_block(Vec::new());
            let body_bb = b.new_block(Vec::new());
            let exit_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::Br {
                target: hdr_bb,
                args: Vec::new(),
            });

            b.cur_bb = hdr_bb;
            let cond_v = lower_val_expr(b, cond, env, None)?;
            b.set_term(SsaTerm::CondBr {
                cond: cond_v,
                then_target: body_bb,
                then_args: Vec::new(),
                else_target: exit_bb,
                else_args: Vec::new(),
            });

            b.cur_bb = body_bb;
            let _ = lower_val_expr(b, body, env, None)?;
            b.set_term(SsaTerm::Br {
                target: hdr_bb,
                args: Vec::new(),
            });

            b.cur_bb = exit_bb;
            let unit = b.fresh_vreg();
            b.set_exc_fact(unit, LocalExcFact::whnf());
            b.emit(SsaInst::ConstInt { dst: unit, val: 0 });
            Ok(unit)
        }
        CoreExpr::Throw(inner) => {
            let exc_reg = lower_val_expr(b, inner, env, None)?;
            if !b.is_reachable_func {
                b.set_term(SsaTerm::Trap);
            } else {
                b.emit(SsaInst::ExcThrow { val: exc_reg });
                if let Some(&catch_bb) = b.catch_stack.last() {
                    b.set_term(SsaTerm::Br {
                        target: catch_bb,
                        args: Vec::new(),
                    });
                } else {
                    return_placeholder(b);
                }
            }
            let dead_bb = b.new_block(Vec::new());
            b.cur_bb = dead_bb;
            Ok(b.fresh_vreg())
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            if !b.exc_expr_may_throw(body, env) {
                return lower_val_expr(b, body, env, reuse_token);
            }
            let catch_bb = b.new_block(Vec::new());
            let res_reg = b.fresh_vreg();
            let join_bb = b.new_block(vec![res_reg]);
            b.catch_stack.push(catch_bb);
            let try_val = lower_val_expr(b, body, env, None)?;
            b.catch_stack.pop();
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![try_val],
            });

            b.cur_bb = catch_bb;
            let exc_reg = b.fresh_vreg();
            b.emit(SsaInst::ExcTake { dst: exc_reg });
            let mut h_env = env.clone();
            h_env.insert(b.syms.resolve(*catch_var).to_owned(), exc_reg);
            let h_val = lower_val_expr(b, handler, &h_env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![h_val],
            });

            let merged = b.exc_fact(try_val).merge(b.exc_fact(h_val));
            b.set_exc_fact(res_reg, merged);
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::RecordMake { .. } | CoreExpr::RecordGet { .. } | CoreExpr::RecordSet { .. } => {
            Err(LowerError::new(
                "unlowered record expression reached mSSA lowering",
            ))
        }
    }
}

/// Returns zero where the function has no result: while an exception is active, or when no case
/// alternative matches. Its type must match the declared result (ADR 0238).
fn return_placeholder(b: &mut FuncBuilder<'_>) {
    let zero = b.fresh_vreg();
    b.emit(if b.returns_float {
        SsaInst::ConstFloat { dst: zero, bits: 0 }
    } else {
        SsaInst::ConstInt { dst: zero, val: 0 }
    });
    b.set_term(SsaTerm::Return { val: zero });
}

pub(super) fn emit_exc_unwind_check(b: &mut FuncBuilder<'_>) {
    let flag = b.fresh_vreg();
    b.set_seed_type(flag, ValType::Scalar);
    b.emit(SsaInst::ExcCheck { dst: flag });
    let exc_bb = b.new_block(Vec::new());
    let ok_bb = b.new_block(Vec::new());
    b.set_term(SsaTerm::CondBr {
        cond: flag,
        then_target: exc_bb,
        then_args: Vec::new(),
        else_target: ok_bb,
        else_args: Vec::new(),
    });
    b.cur_bb = exc_bb;
    if let Some(&catch_bb) = b.catch_stack.last() {
        b.set_term(SsaTerm::Br {
            target: catch_bb,
            args: Vec::new(),
        });
    } else {
        return_placeholder(b);
    }
    b.cur_bb = ok_bb;
}
