use super::*;

pub(super) fn is_rc_managed_type(ty: ValType) -> bool {
    ty.trace_in_ptr_mask()
}

/// Whether an owned value of this type turns a tail call into a call followed by `Drop`.
/// A `SmallInt` never does: it would make loops through closures use stack.
pub(super) fn needs_drop_after_call(ty: ValType) -> bool {
    is_rc_managed_type(ty) && ty != ValType::SmallInt
}

pub(super) fn collect_immortal_vregs(func: &SsaFunc) -> BTreeSet<VReg> {
    let mut immortal = BTreeSet::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::MakeImmortal { obj } = inst {
                immortal.insert(*obj);
            }
        }
    }
    if immortal.is_empty() {
        return immortal;
    }
    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::Copy { dst, src } = inst
                    && immortal.contains(src)
                    && immortal.insert(*dst)
                {
                    changed = true;
                }
            }
        }
    }
    immortal
}

pub(super) fn compute_reused_in_block(func: &SsaFunc) -> Vec<BTreeSet<VReg>> {
    func.blocks
        .iter()
        .map(|bb| {
            bb.insts
                .iter()
                .filter_map(|inst| match inst {
                    SsaInst::DropReuse { src, .. } => Some(*src),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

/// Expands `TailCall` to a non-pub callee that borrows any RC-managed owned argument,
/// and `TailApplyClosure` with RC-managed inputs, into non-tail calls + `Return` so
/// the caller can drop the owned values after the call completes.
pub(super) fn is_trampoline_candidate_func(func: &SsaFunc, cycles: &ClosureCycles) -> bool {
    func.name.ends_with("__1cps")
        || func.name.starts_with("__tramp_k_")
        || cycles.contains(&func.name)
}

pub(super) fn is_empty_capture_tail_closure_vreg(
    func: &SsaFunc,
    root: VReg,
    tail_apply_fns: &BTreeSet<String>,
) -> bool {
    let mut visited = BTreeSet::new();
    let mut stack = vec![root];
    let mut saw_make_closure = false;
    while let Some(v) = stack.pop() {
        if !visited.insert(v) {
            continue;
        }
        let mut found_def = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Copy { dst, src } if *dst == v => {
                        stack.push(*src);
                        found_def = true;
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if *dst == v => {
                        stack.push(*then_val);
                        stack.push(*else_val);
                        found_def = true;
                    }
                    SsaInst::MakeClosure {
                        dst,
                        func: target,
                        captures,
                    } if *dst == v => {
                        let base_target = target.strip_prefix("__wrap_").unwrap_or(target.as_str());
                        if !captures.is_empty() || !tail_apply_fns.contains(base_target) {
                            return false;
                        }
                        saw_make_closure = true;
                        found_def = true;
                    }
                    _ => {}
                }
            }
            for (bi, succ_bb) in func.blocks.iter().enumerate() {
                if let Some(pos) = succ_bb.params.iter().position(|&p| p == v) {
                    found_def = true;
                    for pred_bb in &func.blocks {
                        match &pred_bb.term {
                            SsaTerm::Br { target, args } if *target == bi => {
                                if let Some(&a) = args.get(pos) {
                                    stack.push(a);
                                }
                            }
                            SsaTerm::CondBr {
                                then_target,
                                then_args,
                                else_target,
                                else_args,
                                ..
                            } => {
                                if *then_target == bi
                                    && let Some(&a) = then_args.get(pos)
                                {
                                    stack.push(a);
                                }
                                if *else_target == bi
                                    && let Some(&a) = else_args.get(pos)
                                {
                                    stack.push(a);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !found_def {
            return false;
        }
    }
    saw_make_closure
}

pub(super) fn is_empty_capture_tail_closure_loop(
    func: &SsaFunc,
    closure: VReg,
    args: &[VReg],
    vreg_types: &[ValType],
    tail_apply_fns: &BTreeSet<String>,
) -> bool {
    let mut saw_loop_clo = is_empty_capture_tail_closure_vreg(func, closure, tail_apply_fns);
    if !saw_loop_clo && !func.params.contains(&closure) {
        return false;
    }
    for &a in args {
        if matches!(
            vreg_types.get(a).copied(),
            Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
        ) {
            if is_empty_capture_tail_closure_vreg(func, a, tail_apply_fns) {
                saw_loop_clo = true;
            } else {
                return false;
            }
        }
    }
    saw_loop_clo
}

pub(super) fn expand_non_transferring_tail_calls(
    func: &mut SsaFunc,
    ctx: &RcPassContext<'_>,
    immortal: &BTreeSet<VReg>,
) {
    let &RcPassContext {
        func_borrowed,
        pub_fns,
        trampoline_candidates,
        tail_call_graph,
        tail_apply_fns,
        has_exc,
        cycles,
    } = ctx;
    if trampoline_candidates.contains(func.name.as_str()) {
        return;
    }
    let starts_cycles = cycles.is_origin(&func.name);
    let reaches_caller = |callee: &str| -> bool {
        let mut visited = BTreeSet::new();
        let mut stack = vec![callee.to_owned()];
        while let Some(cur) = stack.pop() {
            if cur == func.name {
                return true;
            }
            if visited.insert(cur.clone())
                && let Some(nexts) = tail_call_graph.get(&cur)
            {
                for n in nexts {
                    stack.push(n.clone());
                }
            }
        }
        false
    };
    let borrowed_params_vregs: BTreeSet<VReg> = func
        .borrowed_params
        .iter()
        .filter_map(|&pi| func.params.get(pi).copied())
        .collect();
    let tail_apply_loop_blocks: Vec<bool> = func
        .blocks
        .iter()
        .map(|bb| {
            if let SsaTerm::TailApplyClosure { closure, args } = &bb.term {
                is_empty_capture_tail_closure_loop(
                    func,
                    *closure,
                    args,
                    &func.vreg_types,
                    tail_apply_fns,
                )
            } else {
                false
            }
        })
        .collect();
    let mut next_vreg = func.num_vregs;
    let mut new_vreg_types = std::mem::take(&mut func.vreg_types);
    let num_blocks = func.blocks.len();
    let mut new_blocks: Vec<SsaBlock> = Vec::new();
    for (bi, bb) in func.blocks.iter_mut().enumerate() {
        let should_expand = match &bb.term {
            SsaTerm::TailCall { func: callee, args } => {
                let callee_pub = pub_fns.contains(callee.as_str());
                if callee_pub
                    || callee == &func.name
                    || trampoline_candidates.contains(callee.as_str())
                    || reaches_caller(callee)
                {
                    false
                } else if let Some(c_borrowed) = func_borrowed.get(callee.as_str()) {
                    args.iter().enumerate().any(|(idx, &a)| {
                        c_borrowed.contains(&idx)
                            && new_vreg_types
                                .get(a)
                                .copied()
                                .is_some_and(needs_drop_after_call)
                            && !immortal.contains(&a)
                            && !borrowed_params_vregs.contains(&a)
                    })
                } else {
                    false
                }
            }
            SsaTerm::TailApplyClosure { closure, args } => {
                if starts_cycles {
                    true
                } else if tail_apply_loop_blocks[bi] {
                    false
                } else {
                    let is_owned_tracked = |v: VReg| -> bool {
                        new_vreg_types
                            .get(v)
                            .copied()
                            .is_some_and(needs_drop_after_call)
                            && !immortal.contains(&v)
                            && !borrowed_params_vregs.contains(&v)
                    };
                    args.len() >= 2
                        || is_owned_tracked(*closure)
                        || args.iter().any(|&a| is_owned_tracked(a))
                }
            }
            _ => false,
        };
        if !should_expand {
            continue;
        }
        let dst = next_vreg;
        next_vreg += 1;
        let term = std::mem::replace(&mut bb.term, SsaTerm::Return { val: dst });
        match term {
            SsaTerm::TailCall { func: callee, args } => {
                new_vreg_types.push(func.ret_type);
                bb.insts.push(SsaInst::Call {
                    dst,
                    func: callee,
                    args,
                });
            }
            SsaTerm::TailApplyClosure { closure, args } => {
                let applied = if starts_cycles {
                    SsaInst::Call {
                        dst,
                        func: cycles.apply_loop(args.len()).to_owned(),
                        args: std::iter::once(closure).chain(args).collect(),
                    }
                } else {
                    SsaInst::ApplyClosure { dst, closure, args }
                };
                if func.ret_type == ValType::Scalar {
                    new_vreg_types.push(ValType::Unknown);
                    let unboxed = next_vreg;
                    next_vreg += 1;
                    new_vreg_types.push(ValType::Scalar);
                    bb.insts.push(applied);
                    bb.insts.push(SsaInst::UnboxInt {
                        dst: unboxed,
                        src: dst,
                    });
                    bb.term = SsaTerm::Return { val: unboxed };
                } else if func.ret_type == ValType::Float64 {
                    // The closure returns a boxed value (ADR 0238).
                    new_vreg_types.push(ValType::Unknown);
                    bb.insts.push(applied);
                    bb.term = return_unboxed_float(
                        dst,
                        has_exc,
                        num_blocks,
                        &mut new_blocks,
                        &mut new_vreg_types,
                        &mut next_vreg,
                        &mut bb.insts,
                    );
                } else {
                    new_vreg_types.push(func.ret_type);
                    bb.insts.push(applied);
                }
            }
            _ => {
                new_vreg_types.push(func.ret_type);
            }
        }
    }
    func.blocks.extend(new_blocks);
    func.num_vregs = next_vreg;
    func.vreg_types = new_vreg_types;
}

pub(super) fn perceus_inst_consuming_args(
    inst: &SsaInst,
    func_borrowed: &BTreeMap<String, BTreeSet<usize>>,
) -> Vec<VReg> {
    match inst {
        SsaInst::AllocCon { fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::MakeBounceClosure {
            captures: fields, ..
        } => fields.clone(),
        SsaInst::AllocReuse { token, fields, .. } => {
            let mut out = fields.clone();
            out.push(*token);
            out
        }
        SsaInst::DropReuse { src, .. } => vec![*src],
        SsaInst::StoreField { val, .. } => vec![*val],
        SsaInst::AllocThunk { captures, .. } => captures.clone(),
        SsaInst::ExcThrow { val } => vec![*val],
        SsaInst::UnOp {
            op: PrimOp::ArrayUnshare,
            arg,
            ..
        } => vec![*arg],
        SsaInst::Call { func, args, .. } => {
            if let Some(borrowed) = func_borrowed.get(func.as_str()) {
                args.iter()
                    .enumerate()
                    .filter(|(idx, _)| !borrowed.contains(idx))
                    .map(|(_, &a)| a)
                    .collect()
            } else {
                args.clone()
            }
        }
        _ => Vec::new(),
    }
}

/// The arguments that a call lends. The callee reads them until it returns, so the caller has to
/// keep a reference, even if the same call also gives one away in another position.
pub(super) fn lent_args(
    callee: &str,
    args: &[VReg],
    func_borrowed: &BTreeMap<String, BTreeSet<usize>>,
) -> BTreeSet<VReg> {
    let Some(borrowed) = func_borrowed.get(callee) else {
        return BTreeSet::new();
    };
    borrowed
        .iter()
        .filter_map(|&idx| args.get(idx).copied())
        .collect()
}

/// Cancels adjacent `Dup { src: r }` followed by `Drop { src: r }` pairs in a block.
pub(super) fn cancel_adjacent_dup_drop(insts: &mut Vec<SsaInst>) {
    let mut out = Vec::with_capacity(insts.len());
    for inst in insts.drain(..) {
        if let (Some(SsaInst::Dup { src: a }), SsaInst::Drop { src: b }) = (out.last(), &inst)
            && a == b
        {
            out.pop();
            continue;
        }
        out.push(inst);
    }
    *insts = out;
}

pub(super) struct RcPassContext<'a> {
    cycles: &'a ClosureCycles,
    has_exc: bool,
    func_borrowed: &'a BTreeMap<String, BTreeSet<usize>>,
    pub_fns: &'a BTreeSet<String>,
    trampoline_candidates: &'a BTreeSet<String>,
    tail_call_graph: &'a BTreeMap<String, BTreeSet<String>>,
    tail_apply_fns: &'a BTreeSet<String>,
}

pub(super) fn insert_perceus_rc_in_func(
    func: &mut SsaFunc,
    ctx: &RcPassContext<'_>,
    reuse_sites: BTreeMap<VReg, ReuseSiteInfo>,
    stats: &mut OptimizationStats,
) {
    let func_borrowed = ctx.func_borrowed;
    let immortal = collect_immortal_vregs(func);
    expand_non_transferring_tail_calls(func, ctx, &immortal);

    let borrowed_vregs: BitSet = {
        let mut bs = BitSet::with_bits(func.num_vregs);
        for &pi in &func.borrowed_params {
            if let Some(&p) = func.params.get(pi) {
                bs.insert(p);
            }
        }
        bs
    };
    let entry_owned_params: Vec<VReg> = func
        .params
        .iter()
        .enumerate()
        .filter(|(pi, _)| !func.borrowed_params.contains(pi))
        .map(|(_, &p)| p)
        .collect();
    let vreg_types = &func.vreg_types;
    let is_tracked = |v: VReg| -> bool {
        vreg_types.get(v).copied().is_some_and(is_rc_managed_type) && !immortal.contains(&v)
    };
    let check_tracked = |v: VReg, stats: &mut OptimizationStats| -> bool {
        if immortal.contains(&v) {
            return false;
        }
        match vreg_types.get(v).copied() {
            Some(ty) if is_rc_managed_type(ty) => true,
            Some(_) => {
                stats.rc_scalar_skipped += 1;
                false
            }
            None => false,
        }
    };

    let (live_in, live_out) = compute_liveness_bitset(func);
    let reused_in_block = compute_reused_in_block(func);

    let n_orig = func.blocks.len();
    let nbits = func.num_vregs;
    let mut preds: Vec<Vec<BlockId>> = vec![Vec::new(); n_orig];
    for (bi, bb) in func.blocks.iter().enumerate() {
        for succ in term_targets(&bb.term) {
            if succ < n_orig {
                preds[succ].push(bi);
            }
        }
    }

    let mut prepends: Vec<Vec<SsaInst>> = vec![Vec::new(); n_orig];
    let mut new_blocks: Vec<SsaBlock> = Vec::new();
    let mut next_block_id = n_orig;

    for bi in 0..n_orig {
        let bb = &func.blocks[bi];
        let (live_after_entry, live_after_inst) = live_after_inst_bitset(bb, &live_out[bi], nbits);

        if bi == 0 {
            for &p in &entry_owned_params {
                if check_tracked(p, stats) && !live_after_entry.contains(p) {
                    prepends[bi].push(SsaInst::Drop { src: p });
                    stats.rc_drops_emitted += 1;
                }
            }
        }
        for &p in &bb.params {
            if check_tracked(p, stats) && !live_after_entry.contains(p) {
                prepends[bi].push(SsaInst::Drop { src: p });
                stats.rc_drops_emitted += 1;
            }
        }

        let mut new_insts = Vec::with_capacity(bb.insts.len());
        let mut pre_dups: BTreeMap<VReg, usize> = BTreeMap::new();
        for (i, inst) in bb.insts.iter().enumerate() {
            if let SsaInst::Dup { src } = inst {
                *pre_dups.entry(*src).or_insert(0) += 1;
                new_insts.push(inst.clone());
                continue;
            }
            if let SsaInst::Drop { .. } = inst {
                pre_dups.clear();
                new_insts.push(inst.clone());
                continue;
            }

            let la = &live_after_inst[i];
            let mut moved_inputs: BTreeSet<VReg> = BTreeSet::new();
            let mut emit_before: Vec<SsaInst> = Vec::new();
            let mut emit_after: Vec<SsaInst> = Vec::new();

            if let SsaInst::Copy { dst, src } = inst {
                if is_tracked(*dst) && la.contains(*dst) {
                    if is_tracked(*src) && !borrowed_vregs.contains(*src) && !la.contains(*src) {
                        moved_inputs.insert(*src);
                    } else {
                        emit_after.push(SsaInst::Dup { src: *dst });
                    }
                }
            } else {
                let consuming = perceus_inst_consuming_args(inst, func_borrowed);
                let mut consume_counts: BTreeMap<VReg, usize> = BTreeMap::new();
                for &r in &consuming {
                    if check_tracked(r, stats) {
                        *consume_counts.entry(r).or_insert(0) += 1;
                    }
                }
                let lent = match inst {
                    SsaInst::Call { func, args, .. } => lent_args(func, args, func_borrowed),
                    _ => BTreeSet::new(),
                };
                for (r, count) in consume_counts {
                    let can_move_one =
                        !borrowed_vregs.contains(r) && !la.contains(r) && !lent.contains(&r);
                    let dups_needed = if can_move_one {
                        moved_inputs.insert(r);
                        count - 1
                    } else {
                        count
                    };
                    let existing = pre_dups.get(&r).copied().unwrap_or(0);
                    for _ in existing..dups_needed {
                        emit_before.push(SsaInst::Dup { src: r });
                    }
                }

                if let Some(dst) = inst_dst(inst)
                    && check_tracked(dst, stats)
                {
                    match inst {
                        SsaInst::LoadField { src, .. } => {
                            if la.contains(dst) && !reused_in_block[bi].contains(src) {
                                emit_after.push(SsaInst::Dup { src: dst });
                            }
                        }
                        SsaInst::Select { .. } => {
                            if la.contains(dst) {
                                emit_after.push(SsaInst::Dup { src: dst });
                            }
                        }
                        _ => {
                            if !la.contains(dst) {
                                emit_after.push(SsaInst::Drop { src: dst });
                                stats.rc_drops_emitted += 1;
                            }
                        }
                    }
                }
            }

            let mut seen_borrow = BTreeSet::new();
            for_each_inst_input(inst, |r| {
                if check_tracked(r, stats)
                    && seen_borrow.insert(r)
                    && !borrowed_vregs.contains(r)
                    && !la.contains(r)
                    && !moved_inputs.contains(&r)
                {
                    emit_after.push(SsaInst::Drop { src: r });
                    stats.rc_drops_emitted += 1;
                }
            });

            pre_dups.clear();
            new_insts.extend(emit_before);
            new_insts.push(inst.clone());
            new_insts.extend(emit_after);
        }
        cancel_adjacent_dup_drop(&mut new_insts);

        let mut live_before_term = BitSet::with_bits(nbits);
        live_before_term.copy_from(&live_out[bi]);
        for r in term_inputs(&bb.term) {
            live_before_term.insert(r);
        }
        let mut new_term = bb.term.clone();
        match &mut new_term {
            SsaTerm::Return { val } => {
                if check_tracked(*val, stats) && borrowed_vregs.contains(*val) {
                    new_insts.push(SsaInst::Dup { src: *val });
                }
            }
            SsaTerm::TailCall { func: callee, args } => {
                let callee_borrowed = func_borrowed.get(callee.as_str());
                let mut counts: BTreeMap<VReg, usize> = BTreeMap::new();
                for (idx, &a) in args.iter().enumerate() {
                    if callee_borrowed.is_none_or(|b| !b.contains(&idx)) && check_tracked(a, stats)
                    {
                        *counts.entry(a).or_insert(0) += 1;
                    }
                }
                // A `SmallInt` passed to a borrowed position stays alive: nobody can release
                // it after the tail call.
                let mut moved: BTreeSet<VReg> = args
                    .iter()
                    .copied()
                    .filter(|a| vreg_types.get(*a) == Some(&ValType::SmallInt))
                    .filter(|a| !counts.contains_key(a))
                    .collect();
                for (r, count) in counts {
                    let can_move_one = !borrowed_vregs.contains(r);
                    let dups_needed = if can_move_one {
                        moved.insert(r);
                        count - 1
                    } else {
                        count
                    };
                    for _ in 0..dups_needed {
                        new_insts.push(SsaInst::Dup { src: r });
                    }
                }
                for v in live_before_term.iter() {
                    if is_tracked(v) && !borrowed_vregs.contains(v) && !moved.contains(&v) {
                        new_insts.push(SsaInst::Drop { src: v });
                        stats.rc_drops_emitted += 1;
                    }
                }
            }
            SsaTerm::Br { target, args } => {
                let succ_live = live_in.get(*target);
                let mut counts: BTreeMap<VReg, usize> = BTreeMap::new();
                for &a in args.iter() {
                    if check_tracked(a, stats) {
                        *counts.entry(a).or_insert(0) += 1;
                    }
                }
                let mut moved = BTreeSet::new();
                for (r, count) in counts {
                    let can_move_one =
                        !borrowed_vregs.contains(r) && succ_live.is_none_or(|s| !s.contains(r));
                    let dups_needed = if can_move_one {
                        moved.insert(r);
                        count - 1
                    } else {
                        count
                    };
                    for _ in 0..dups_needed {
                        new_insts.push(SsaInst::Dup { src: r });
                    }
                }
                for v in live_before_term.iter() {
                    if is_tracked(v)
                        && !borrowed_vregs.contains(v)
                        && succ_live.is_none_or(|s| !s.contains(v))
                        && !moved.contains(&v)
                    {
                        new_insts.push(SsaInst::Drop { src: v });
                        stats.rc_drops_emitted += 1;
                    }
                }
            }
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                let mut plan_edge = |target: BlockId, args: &[VReg]| -> Vec<SsaInst> {
                    let succ_live = live_in.get(target);
                    let mut ops = Vec::new();
                    let mut counts: BTreeMap<VReg, usize> = BTreeMap::new();
                    for &a in args {
                        if check_tracked(a, stats) {
                            *counts.entry(a).or_insert(0) += 1;
                        }
                    }
                    let mut moved = BTreeSet::new();
                    for (r, count) in counts {
                        let can_move_one =
                            !borrowed_vregs.contains(r) && succ_live.is_none_or(|s| !s.contains(r));
                        let dups_needed = if can_move_one {
                            moved.insert(r);
                            count - 1
                        } else {
                            count
                        };
                        for _ in 0..dups_needed {
                            ops.push(SsaInst::Dup { src: r });
                        }
                    }
                    for v in live_before_term.iter() {
                        if is_tracked(v)
                            && !borrowed_vregs.contains(v)
                            && succ_live.is_none_or(|s| !s.contains(v))
                            && !moved.contains(&v)
                        {
                            ops.push(SsaInst::Drop { src: v });
                            stats.rc_drops_emitted += 1;
                        }
                    }
                    ops
                };

                let then_ops = plan_edge(*then_target, then_args);
                let else_ops = plan_edge(*else_target, else_args);

                if !then_ops.is_empty() {
                    if *then_target < n_orig
                        && *then_target != 0
                        && preds[*then_target].len() == 1
                        && *then_target != *else_target
                    {
                        prepends[*then_target].extend(then_ops);
                    } else {
                        let edge_id = next_block_id;
                        next_block_id += 1;
                        let orig_target = *then_target;
                        let orig_args = std::mem::take(then_args);
                        *then_target = edge_id;
                        new_blocks.push(SsaBlock {
                            id: edge_id,
                            params: Vec::new(),
                            insts: then_ops,
                            term: SsaTerm::Br {
                                target: orig_target,
                                args: orig_args,
                            },
                        });
                    }
                }
                if !else_ops.is_empty() {
                    if *else_target < n_orig
                        && *else_target != 0
                        && preds[*else_target].len() == 1
                        && *else_target != *then_target
                    {
                        prepends[*else_target].extend(else_ops);
                    } else {
                        let edge_id = next_block_id;
                        next_block_id += 1;
                        let orig_target = *else_target;
                        let orig_args = std::mem::take(else_args);
                        *else_target = edge_id;
                        new_blocks.push(SsaBlock {
                            id: edge_id,
                            params: Vec::new(),
                            insts: else_ops,
                            term: SsaTerm::Br {
                                target: orig_target,
                                args: orig_args,
                            },
                        });
                    }
                }
            }
            _ => {}
        }

        let bb_mut = &mut func.blocks[bi];
        bb_mut.insts = new_insts;
        bb_mut.term = new_term;
    }

    for (bi, ops) in prepends.into_iter().enumerate() {
        if !ops.is_empty() {
            let old = std::mem::take(&mut func.blocks[bi].insts);
            let mut merged = ops;
            merged.extend(old);
            func.blocks[bi].insts = merged;
        }
    }
    func.blocks.extend(new_blocks);

    // Finalize reuse sites AFTER liveness and RC emission so compensating Drops for unused
    // RC fields are never double-dropped on the rc > 1 fallback edge, and branchless
    // AllocReuse never triggers premature Drop(scrut) or Dup(LoadField).
    finalize_reuse_sites(func, reuse_sites, stats);
}

pub(super) fn collect_zero_vregs(func: &SsaFunc) -> BTreeSet<VReg> {
    let mut zeros = BTreeSet::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::ConstInt { dst, val: 0 } = inst {
                zeros.insert(*dst);
            }
        }
    }
    zeros
}

pub(super) fn find_eq_zero_idx_in_block(
    bb: &SsaBlock,
    tok: VReg,
    zero_vregs: &BTreeSet<VReg>,
) -> Option<(usize, VReg)> {
    for (i, inst) in bb.insts.iter().enumerate() {
        if let SsaInst::BinOp {
            dst,
            op: PrimOp::Eq,
            lhs,
            rhs,
        } = inst
            && ((*lhs == tok && zero_vregs.contains(rhs))
                || (*rhs == tok && zero_vregs.contains(lhs)))
        {
            return Some((i, *dst));
        }
    }
    None
}

pub(super) fn finalize_reuse_sites(
    func: &mut SsaFunc,
    reuse_sites: BTreeMap<VReg, ReuseSiteInfo>,
    stats: &mut OptimizationStats,
) {
    if reuse_sites.is_empty() {
        return;
    }
    let zero_vregs = collect_zero_vregs(func);
    for (tok, site) in reuse_sites {
        let mut loc = None;
        'find: for (bi, bb) in func.blocks.iter().enumerate() {
            for (ii, inst) in bb.insts.iter().enumerate() {
                if let SsaInst::DropReuse { dst_token, .. } = inst
                    && *dst_token == tok
                {
                    loc = Some((bi, ii));
                    break 'find;
                }
            }
        }
        let Some((bb_idx, pos)) = loc else {
            continue;
        };

        if site.guaranteed_unique {
            // Replace DropReuse with Drop of every unused RC-managed field before AllocReuse.
            let mut drop_insts: Vec<SsaInst> = Vec::with_capacity(site.unused_rc_fields.len());
            for &f in &site.unused_rc_fields {
                drop_insts.push(SsaInst::Drop { src: f });
                stats.rc_drops_emitted += 1;
            }
            let eq_info = find_eq_zero_idx_in_block(&func.blocks[bb_idx], tok, &zero_vregs);
            let mut bypass_eq_idx = None;
            let mut bypass_target = None;
            if let Some((eq_idx, eq_dst)) = eq_info
                && let SsaTerm::CondBr {
                    cond,
                    else_target,
                    else_args,
                    ..
                } = &func.blocks[bb_idx].term
                && *cond == eq_dst
                && else_args.is_empty()
            {
                let mut used_elsewhere = false;
                for (obi, obb) in func.blocks.iter().enumerate() {
                    for (oii, oinst) in obb.insts.iter().enumerate() {
                        if obi == bb_idx && oii == eq_idx {
                            continue;
                        }
                        for_each_inst_input(oinst, |r| {
                            if r == eq_dst {
                                used_elsewhere = true;
                            }
                        });
                    }
                    if obi != bb_idx {
                        for r in term_inputs(&obb.term) {
                            if r == eq_dst {
                                used_elsewhere = true;
                            }
                        }
                    }
                }
                if !used_elsewhere {
                    bypass_eq_idx = Some(eq_idx);
                    bypass_target = Some(*else_target);
                }
            }
            let old_insts = std::mem::take(&mut func.blocks[bb_idx].insts);
            let mut new_insts = Vec::with_capacity(old_insts.len() + drop_insts.len());
            for (i, inst) in old_insts.into_iter().enumerate() {
                if i == pos {
                    new_insts.extend(drop_insts.iter().cloned());
                    continue;
                }
                if Some(i) == bypass_eq_idx {
                    continue;
                }
                new_insts.push(inst);
            }
            func.blocks[bb_idx].insts = new_insts;
            if let Some(target) = bypass_target {
                func.blocks[bb_idx].term = SsaTerm::Br {
                    target,
                    args: Vec::new(),
                };
            }
            for bb in &mut func.blocks {
                for inst in &mut bb.insts {
                    if let SsaInst::AllocReuse {
                        token,
                        guaranteed_unique,
                        ..
                    } = inst
                        && *token == tok
                    {
                        *token = site.scrut_reg;
                        *guaranteed_unique = true;
                        stats.branchless_reuse_allocs += 1;
                    }
                }
            }
        } else if !site.unused_rc_fields.is_empty() {
            let eq_info = find_eq_zero_idx_in_block(&func.blocks[bb_idx], tok, &zero_vregs);
            let drop_insts: Vec<SsaInst> = site
                .unused_rc_fields
                .iter()
                .map(|&f| {
                    stats.rc_drops_emitted += 1;
                    SsaInst::Drop { src: f }
                })
                .collect();
            let has_matching_cond = eq_info.is_some_and(|(_, eq_dst)| {
                matches!(&func.blocks[bb_idx].term, SsaTerm::CondBr { cond, .. } if *cond == eq_dst)
            });
            if has_matching_cond {
                let drop_id = func.blocks.len();
                let (orig_else_target, orig_else_args) = match &mut func.blocks[bb_idx].term {
                    SsaTerm::CondBr {
                        else_target,
                        else_args,
                        ..
                    } => {
                        let t = *else_target;
                        let a = std::mem::take(else_args);
                        *else_target = drop_id;
                        (t, a)
                    }
                    _ => unreachable!(),
                };
                func.blocks.push(SsaBlock {
                    id: drop_id,
                    params: Vec::new(),
                    insts: drop_insts,
                    term: SsaTerm::Br {
                        target: orig_else_target,
                        args: orig_else_args,
                    },
                });
            } else {
                let rest = func.blocks[bb_idx].insts.split_off(pos + 1);
                let orig_term = std::mem::replace(&mut func.blocks[bb_idx].term, SsaTerm::Trap);
                let drop_id = func.blocks.len();
                let rest_id = drop_id + 1;
                let zero = func.num_vregs;
                func.num_vregs += 1;
                func.vreg_types.push(ValType::Scalar);
                let is_unique = func.num_vregs;
                func.num_vregs += 1;
                func.vreg_types.push(ValType::Scalar);
                func.blocks[bb_idx]
                    .insts
                    .push(SsaInst::ConstInt { dst: zero, val: 0 });
                func.blocks[bb_idx].insts.push(SsaInst::BinOp {
                    dst: is_unique,
                    op: PrimOp::Ne,
                    lhs: tok,
                    rhs: zero,
                });
                func.blocks[bb_idx].term = SsaTerm::CondBr {
                    cond: is_unique,
                    then_target: drop_id,
                    then_args: Vec::new(),
                    else_target: rest_id,
                    else_args: Vec::new(),
                };
                func.blocks.push(SsaBlock {
                    id: drop_id,
                    params: Vec::new(),
                    insts: drop_insts,
                    term: SsaTerm::Br {
                        target: rest_id,
                        args: Vec::new(),
                    },
                });
                func.blocks.push(SsaBlock {
                    id: rest_id,
                    params: Vec::new(),
                    insts: rest,
                    term: orig_term,
                });
            }
        }
    }
}

pub(super) fn vreg_aliases(blocks: &[SsaBlock], reg: VReg) -> BTreeSet<VReg> {
    let mut visited = BTreeSet::new();
    let mut worklist = vec![reg];
    while let Some(v) = worklist.pop() {
        if !visited.insert(v) {
            continue;
        }
        for b in blocks {
            for inst in &b.insts {
                if let SsaInst::Copy { dst, src } = inst
                    && *src == v
                {
                    worklist.push(*dst);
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
    visited
}

/// Inserts general Perceus `Dup` and `Drop` instructions across all RC-managed values
/// (`HeapPtr`, `Bytes`, `HostOpaque`, `Unknown`) using the unified ownership summary and
/// reuse plans (root ADR 0104, ADR 0146).
pub(super) fn insert_perceus_rc(
    program: &mut SsaProgram,
    ownership: &BTreeMap<String, OwnershipSummary>,
    mut reuse_plans: BTreeMap<String, BTreeMap<VReg, ReuseSiteInfo>>,
    stats: &mut OptimizationStats,
) {
    let pub_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| f.is_pub && f.name != "main")
        .map(|f| f.name.clone())
        .collect();
    let trampoline_candidates: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| is_trampoline_candidate_func(f, &program.closure_cycles))
        .map(|f| f.name.clone())
        .collect();
    let tail_call_graph: BTreeMap<String, BTreeSet<String>> = program
        .funcs
        .iter()
        .map(|f| {
            let callees = f
                .blocks
                .iter()
                .filter_map(|bb| match &bb.term {
                    SsaTerm::TailCall { func, .. } => Some(func.clone()),
                    _ => None,
                })
                .collect();
            (f.name.clone(), callees)
        })
        .collect();
    plan_apply_loops(program);
    let cycles = std::mem::take(&mut program.closure_cycles);
    let func_borrowed: BTreeMap<String, BTreeSet<usize>> = ownership
        .iter()
        .map(|(name, summary)| (name.clone(), summary.borrowed_params.clone()))
        .chain(
            cycles
                .apply_loops()
                .map(|(n, name)| (name.to_owned(), (0..=n).collect())),
        )
        .collect();
    let tail_apply_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| {
            f.blocks
                .iter()
                .any(|bb| matches!(bb.term, SsaTerm::TailApplyClosure { .. }))
        })
        .map(|f| f.name.clone())
        .collect();

    let has_exc = program_has_exceptions(program);
    let ctx = RcPassContext {
        func_borrowed: &func_borrowed,
        pub_fns: &pub_fns,
        trampoline_candidates: &trampoline_candidates,
        tail_call_graph: &tail_call_graph,
        tail_apply_fns: &tail_apply_fns,
        has_exc,
        cycles: &cycles,
    };
    for func in &mut program.funcs {
        let sites = reuse_plans.remove(&func.name).unwrap_or_default();
        insert_perceus_rc_in_func(func, &ctx, sites, stats);
    }
    program.closure_cycles = cycles;
    add_apply_loops(program);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0174_i6_counted_types_match_traced_types() {
        for ty in [
            ValType::Scalar,
            ValType::HeapPtr,
            ValType::SmallInt,
            ValType::TaggedImm63,
            ValType::HostOpaque,
            ValType::Float64,
            ValType::Bytes,
            ValType::Simd128,
            ValType::Simd256,
            ValType::Unknown,
        ] {
            assert_eq!(is_rc_managed_type(ty), ty.trace_in_ptr_mask(), "{ty:?}");
            assert_eq!(
                needs_drop_after_call(ty),
                ty.trace_in_ptr_mask() && ty != ValType::SmallInt,
                "{ty:?}"
            );
        }
    }
}
