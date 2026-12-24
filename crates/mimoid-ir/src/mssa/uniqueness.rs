use super::*;

pub(super) fn step_uniqueness_inst(
    inst: &SsaInst,
    unique: &mut BitSet,
    immortal: &BitSet,
    borrowed_vregs: &BitSet,
    live_after: Option<&BitSet>,
) {
    match inst {
        SsaInst::AllocCon { dst, fields, .. } => {
            for &r in fields {
                unique.remove(r);
            }
            if !immortal.contains(*dst) {
                unique.insert(*dst);
            }
        }
        SsaInst::AllocReuse {
            dst, token, fields, ..
        } => {
            unique.remove(*token);
            for &r in fields {
                unique.remove(r);
            }
            if !immortal.contains(*dst) {
                unique.insert(*dst);
            }
        }
        SsaInst::LoadTag { dst, .. } => {
            unique.remove(*dst);
        }
        SsaInst::LoadField { dst, .. } => {
            unique.remove(*dst);
        }
        SsaInst::Dup { src }
        | SsaInst::MakeImmortal { obj: src }
        | SsaInst::MakeCyclic { obj: src } => {
            unique.remove(*src);
        }
        SsaInst::Drop { src } | SsaInst::DropReuse { src, .. } => {
            unique.remove(*src);
        }
        SsaInst::Copy { dst, src } => {
            let was_unique = unique.remove(*src);
            let src_still_live = live_after.is_some_and(|la| la.contains(*src));
            if was_unique && !borrowed_vregs.contains(*src) && !src_still_live {
                unique.insert(*dst);
            } else {
                unique.remove(*dst);
            }
        }
        other => {
            for_each_inst_input(other, |r| {
                unique.remove(r);
            });
            if let Some(dst) = inst_dst(other) {
                unique.remove(dst);
            }
        }
    }
}

/// Returns true iff every path from `(start_bb, start_inst + 1)` executes
/// `AllocReuse { token: tok, .. }` before exiting the function or looping back to `start_bb`.
fn is_token_consumed_on_all_paths(
    func: &SsaFunc,
    start_bb: BlockId,
    start_inst: usize,
    tok: VReg,
) -> bool {
    let consumes_tok =
        |inst: &SsaInst| matches!(inst, SsaInst::AllocReuse { token, .. } if *token == tok);
    if func.blocks[start_bb]
        .insts
        .iter()
        .skip(start_inst + 1)
        .any(consumes_tok)
    {
        return true;
    }
    let mut visited = BTreeSet::new();
    visited.insert(start_bb);
    let mut stack = Vec::new();
    let start_succs = term_targets(&func.blocks[start_bb].term);
    if start_succs.is_empty() {
        return false;
    }
    for succ in start_succs {
        if succ == start_bb {
            return false;
        }
        stack.push(succ);
    }
    while let Some(bi) = stack.pop() {
        if !visited.insert(bi) {
            continue;
        }
        let Some(bb) = func.blocks.get(bi) else {
            return false;
        };
        if bb.insts.iter().any(consumes_tok) {
            continue;
        }
        let succs = term_targets(&bb.term);
        if succs.is_empty() {
            return false;
        }
        for succ in succs {
            if succ == start_bb {
                return false;
            }
            stack.push(succ);
        }
    }
    true
}

/// Legacy entry point retained for callers running standalone uniqueness analysis (ADR 0092, ADR 0146).
pub fn analyze_uniqueness_and_branchless_reuse(
    program: &mut SsaProgram,
    stats: &mut OptimizationStats,
) {
    let ownership = analyze_ownership_and_borrowing(program);
    let mut plans = plan_reuse_and_uniqueness(program, &[], &ownership, true, stats);
    for func in &mut program.funcs {
        let sites = plans.remove(&func.name).unwrap_or_default();
        finalize_reuse_sites(func, sites, stats);
    }
}

/// The constructor tag of `src` in block `bi`: the tag it was built with, or the one checked in
/// `bi` or in a block that always runs before it. `known_tags` comes from
/// `compute_known_tags_per_bb`.
fn tag_at(
    known_tags: &[BTreeMap<VReg, u32>],
    built_tags: &BTreeMap<VReg, u32>,
    preds: &[Vec<BlockId>],
    bi: BlockId,
    src: VReg,
) -> Option<u32> {
    if let Some(&tag) = built_tags.get(&src) {
        return Some(tag);
    }
    let mut seen = BTreeSet::new();
    let mut bi = bi;
    while seen.insert(bi) {
        if let Some(&tag) = known_tags[bi].get(&src) {
            return Some(tag);
        }
        let &[pred] = &preds[bi][..] else {
            return None;
        };
        bi = pred;
    }
    None
}

/// Validates `DropReuse` safety, computes `fallback_dup_fields` / `unused_rc_fields`,
/// downgrades unsafe reuse sites to `AllocCon`, and runs forward uniqueness analysis
/// (before any `Dup` insertion!) to determine `guaranteed_unique` (root ADR 0092, ADR 0146).
///
/// `ctor_layouts` has the field kinds of each function of `program`, as used for boxing. A field
/// that nothing reads is dropped by its kind there. When the constructor or its layout is not
/// known, the cell is not reused, and its own `Drop` releases the fields by the cell's pointer
/// mask.
pub fn plan_reuse_and_uniqueness(
    program: &mut SsaProgram,
    ctor_layouts: &[CtorFieldLayoutMap],
    ownership: &BTreeMap<String, OwnershipSummary>,
    optimize: bool,
    _stats: &mut OptimizationStats,
) -> BTreeMap<String, BTreeMap<VReg, ReuseSiteInfo>> {
    let mut plans: BTreeMap<String, BTreeMap<VReg, ReuseSiteInfo>> = BTreeMap::new();

    for (fi, func) in program.funcs.iter_mut().enumerate() {
        let n = func.blocks.len();
        if n == 0 {
            continue;
        }
        let nbits = func.num_vregs;
        let mut immortal = BitSet::with_bits(nbits);
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::MakeImmortal { obj } = inst {
                    immortal.insert(*obj);
                }
            }
        }
        let summary = ownership.get(&func.name);
        let mut borrowed_vregs = BitSet::with_bits(nbits);
        if let Some(sum) = summary {
            for &pi in &sum.borrowed_params {
                if let Some(&p) = func.params.get(pi) {
                    borrowed_vregs.insert(p);
                }
            }
        } else {
            for &pi in &func.borrowed_params {
                if let Some(&p) = func.params.get(pi) {
                    borrowed_vregs.insert(p);
                }
            }
        }

        let mut preds_simple: Vec<Vec<BlockId>> = vec![Vec::new(); n];
        for bb in &func.blocks {
            for succ in term_targets(&bb.term) {
                if succ < n {
                    preds_simple[succ].push(bb.id);
                }
            }
        }

        let mut load_field_from: BTreeMap<VReg, VReg> = BTreeMap::new();
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::LoadField { dst, src, .. } = inst {
                    load_field_from.insert(*dst, *src);
                }
            }
        }

        // Synthesize LoadField for any field slot `0..arity` of a DropReuse whose LoadField was
        // already removed by DCE, so unused RC-managed fields are never leaked when `rc == 1`.
        let mut synth_inserts: Vec<(BlockId, usize, Vec<SsaInst>)> = Vec::new();
        let mut unknown_fields: BTreeSet<VReg> = BTreeSet::new();
        let has_reuse = func
            .blocks
            .iter()
            .flat_map(|bb| &bb.insts)
            .any(|i| matches!(i, SsaInst::DropReuse { .. }));
        let known_tags = if has_reuse {
            compute_known_tags_per_bb(func)
        } else {
            Vec::new()
        };
        let mut built_tags: BTreeMap<VReg, u32> = BTreeMap::new();
        if has_reuse {
            for inst in func.blocks.iter().flat_map(|bb| &bb.insts) {
                if let SsaInst::AllocCon { dst, tag, .. } | SsaInst::AllocReuse { dst, tag, .. } =
                    inst
                {
                    built_tags.insert(*dst, *tag);
                }
            }
        }
        for bi in 0..n {
            let bb = &func.blocks[bi];
            for (ii, inst) in bb.insts.iter().enumerate() {
                let SsaInst::DropReuse {
                    dst_token,
                    src,
                    arity,
                } = inst
                else {
                    continue;
                };
                if *arity == 0 {
                    continue;
                }
                let mut present_indices = BTreeSet::new();
                for prev in &bb.insts[..ii] {
                    if let SsaInst::LoadField {
                        src: f_src, index, ..
                    } = prev
                        && f_src == src
                    {
                        present_indices.insert(*index);
                    }
                }
                let mut missing = Vec::new();
                let kinds = ctor_layouts.get(fi).and_then(|layout| {
                    let tag = tag_at(&known_tags, &built_tags, &preds_simple, bi, *src)?;
                    // Boxing keeps every field of a constructor without a layout uniform.
                    Some(layout.get(&tag).map_or(&[][..], Vec::as_slice))
                });
                for idx in 0..*arity {
                    if !present_indices.contains(&idx) {
                        let Some(kinds) = kinds else {
                            unknown_fields.insert(*dst_token);
                            break;
                        };
                        let f_vreg = func.num_vregs;
                        func.num_vregs += 1;
                        func.vreg_types.push(
                            kinds
                                .get(idx)
                                .and_then(|k| k.exact_val_type())
                                .unwrap_or(ValType::Unknown),
                        );
                        load_field_from.insert(f_vreg, *src);
                        missing.push(SsaInst::LoadField {
                            dst: f_vreg,
                            src: *src,
                            index: idx,
                        });
                    }
                }
                if !missing.is_empty() {
                    synth_inserts.push((bi, ii, missing));
                }
            }
        }
        if !synth_inserts.is_empty() {
            // Insert from back to front per block so earlier indices stay valid.
            synth_inserts.sort_by_key(|(bi, ii, _)| (*bi, std::cmp::Reverse(*ii)));
            for (bi, ii, missing) in synth_inserts {
                let bb = &mut func.blocks[bi];
                let tail = bb.insts.split_off(ii);
                bb.insts.extend(missing);
                bb.insts.extend(tail);
            }
        }
        let nbits = func.num_vregs;
        immortal.ensure_bits(nbits);
        borrowed_vregs.ensure_bits(nbits);

        // First discover every DropReuse site and any matching (eq_idx, dup_bb, cont_bb).
        #[derive(Clone)]
        struct RawSite {
            bb_idx: BlockId,
            inst_idx: usize,
            tok: VReg,
            src: VReg,
            eq_idx: Option<usize>,
            dup_bb: Option<BlockId>,
            cont_bb: Option<BlockId>,
        }
        let zero_vregs = collect_zero_vregs(func);
        let mut raw_sites: Vec<RawSite> = Vec::new();
        for bi in 0..n {
            let bb = &func.blocks[bi];
            for (ii, inst) in bb.insts.iter().enumerate() {
                let SsaInst::DropReuse { dst_token, src, .. } = inst else {
                    continue;
                };
                let mut eq_idx = None;
                let mut dup_bb = None;
                let mut cont_bb = None;
                if let Some((e_idx, e_dst)) = find_eq_zero_idx_in_block(bb, *dst_token, &zero_vregs)
                    && let SsaTerm::CondBr {
                        cond,
                        then_target,
                        then_args,
                        else_target,
                        else_args,
                    } = &bb.term
                    && *cond == e_dst
                    && then_args.is_empty()
                    && else_args.is_empty()
                    && *then_target < n
                    && *else_target < n
                    && *then_target != *else_target
                    && preds_simple[*then_target].len() == 1
                {
                    let tb = &func.blocks[*then_target];
                    let only_dups = tb.params.is_empty()
                        && tb.insts.iter().all(|i| matches!(i, SsaInst::Dup { .. }))
                        && matches!(&tb.term, SsaTerm::Br { target, args } if *target == *else_target && args.is_empty());
                    if only_dups {
                        eq_idx = Some(e_idx);
                        dup_bb = Some(*then_target);
                        cont_bb = Some(*else_target);
                    }
                }
                raw_sites.push(RawSite {
                    bb_idx: bi,
                    inst_idx: ii,
                    tok: *dst_token,
                    src: *src,
                    eq_idx,
                    dup_bb,
                    cont_bb,
                });
            }
        }

        if raw_sites.is_empty() {
            continue;
        }

        // Clear stale Dups emitted by lower_func inside matched dup_bbs before computing liveness,
        // so dead fields DCE'd during SSA optimization are not kept artificially live.
        for rs in &raw_sites {
            if let Some(dbb) = rs.dup_bb {
                func.blocks[dbb].insts.clear();
            }
        }

        let (live_in, live_out) = compute_liveness_bitset(func);

        let mut drop_reuse_to_remove: BTreeSet<(BlockId, usize)> = BTreeSet::new();
        let mut eq_to_remove: BTreeSet<(BlockId, usize)> = BTreeSet::new();
        let mut bypass_cond: BTreeMap<BlockId, BlockId> = BTreeMap::new();
        let mut downgraded_tokens: BTreeSet<VReg> = BTreeSet::new();
        let mut func_sites: BTreeMap<VReg, ReuseSiteInfo> = BTreeMap::new();

        let is_tracked = |ty_slice: &[ValType], v: VReg| -> bool {
            ty_slice.get(v).copied().is_some_and(is_rc_managed_type) && !immortal.contains(v)
        };

        for rs in &raw_sites {
            let bb = &func.blocks[rs.bb_idx];
            let (_, live_after_inst) = live_after_inst_bitset(bb, &live_out[rs.bb_idx], nbits);

            // Collect RC-managed fields loaded directly from `rs.src` before `DropReuse`.
            let mut loaded_fields: Vec<(usize, VReg)> = Vec::new();
            let mut copy_from_loaded_src = false;
            let mut copy_sources_loaded: BTreeSet<VReg> = BTreeSet::new();
            for (ii, inst) in bb.insts[..rs.inst_idx].iter().enumerate() {
                if let SsaInst::LoadField { dst, src, .. } = inst {
                    copy_sources_loaded.insert(*src);
                    if *src == rs.src && is_tracked(&func.vreg_types, *dst) {
                        loaded_fields.push((ii, *dst));
                    }
                }
                if let SsaInst::Copy { dst, src } = inst
                    && *dst == rs.src
                    && copy_sources_loaded.contains(src)
                {
                    copy_from_loaded_src = true;
                }
            }
            // Verify no loaded field was consumed or touched between its LoadField and DropReuse.
            let mut field_touched_before_reuse = false;
            for &(lf_idx, f_vreg) in &loaded_fields {
                for inst in &bb.insts[(lf_idx + 1)..rs.inst_idx] {
                    for_each_inst_input(inst, |r| {
                        if r == f_vreg {
                            field_touched_before_reuse = true;
                        }
                    });
                }
            }
            // Verify `rs.tok` is only used by its matching eq-zero check and AllocReuse token slots.
            let mut tok_escapes = false;
            for (obi, obb) in func.blocks.iter().enumerate() {
                for (oii, oinst) in obb.insts.iter().enumerate() {
                    if obi == rs.bb_idx && oii == rs.inst_idx {
                        continue;
                    }
                    if obi == rs.bb_idx && Some(oii) == rs.eq_idx {
                        continue;
                    }
                    match oinst {
                        SsaInst::AllocReuse { token, fields, .. } => {
                            if fields.contains(&rs.tok) {
                                tok_escapes = true;
                            }
                            let _ = token;
                        }
                        other => {
                            for_each_inst_input(other, |r| {
                                if r == rs.tok {
                                    tok_escapes = true;
                                }
                            });
                        }
                    }
                }
                for r in term_inputs(&obb.term) {
                    if r == rs.tok {
                        tok_escapes = true;
                    }
                }
            }

            // Verify `rs.tok` is consumed by `AllocReuse` on every finite exit (and cannot
            // loop back to re-execute `DropReuse` without being consumed), since `DropReuse`
            // returns an unfreed cell pointer when `rc == 1` and `dst_token` is typed Scalar.
            let tok_always_consumed =
                is_token_consumed_on_all_paths(func, rs.bb_idx, rs.inst_idx, rs.tok);

            let src_tracked = is_tracked(&func.vreg_types, rs.src);
            let src_borrowed = borrowed_vregs.contains(rs.src);
            let src_live_after = live_after_inst[rs.inst_idx].contains(rs.src);

            let live_at_use = if let Some(cont_bb) = rs.cont_bb {
                &live_in[cont_bb]
            } else {
                &live_after_inst[rs.inst_idx]
            };

            let mut fallback_dup_fields = Vec::new();
            let mut unused_rc_fields = Vec::new();
            for &(_, f_vreg) in &loaded_fields {
                if live_at_use.contains(f_vreg) {
                    fallback_dup_fields.push(f_vreg);
                } else {
                    unused_rc_fields.push(f_vreg);
                }
            }

            let missing_dup_bb = !fallback_dup_fields.is_empty() && rs.dup_bb.is_none();
            let unsafe_reuse = !src_tracked
                || src_borrowed
                || src_live_after
                || copy_from_loaded_src
                || field_touched_before_reuse
                || tok_escapes
                || !tok_always_consumed
                || missing_dup_bb
                || unknown_fields.contains(&rs.tok);

            if unsafe_reuse {
                drop_reuse_to_remove.insert((rs.bb_idx, rs.inst_idx));
                if let (Some(e_idx), Some(cont_bb)) = (rs.eq_idx, rs.cont_bb) {
                    eq_to_remove.insert((rs.bb_idx, e_idx));
                    bypass_cond.insert(rs.bb_idx, cont_bb);
                }
                downgraded_tokens.insert(rs.tok);
            } else {
                func_sites.insert(
                    rs.tok,
                    ReuseSiteInfo {
                        drop_reuse_bb: rs.bb_idx,
                        drop_reuse_inst: rs.inst_idx,
                        scrut_reg: rs.src,
                        parent_scrut: load_field_from.get(&rs.src).copied(),
                        fallback_dup_fields,
                        unused_rc_fields,
                        guaranteed_unique: false,
                    },
                );
            }
        }

        // Re-populate dup_bbs of valid reuse sites with exact fallback_dup_fields.
        for rs in &raw_sites {
            if let (Some(dbb), Some(site)) = (rs.dup_bb, func_sites.get(&rs.tok)) {
                func.blocks[dbb].insts = site
                    .fallback_dup_fields
                    .iter()
                    .map(|&f| SsaInst::Dup { src: f })
                    .collect();
            }
        }

        // Apply downgrades (remove unsafe DropReuse, bypass its CondBr, rewrite AllocReuse -> AllocCon).
        if !downgraded_tokens.is_empty() {
            for (bi, bb) in func.blocks.iter_mut().enumerate() {
                let old = std::mem::take(&mut bb.insts);
                let mut new_insts = Vec::with_capacity(old.len());
                for (ii, inst) in old.into_iter().enumerate() {
                    if drop_reuse_to_remove.contains(&(bi, ii)) || eq_to_remove.contains(&(bi, ii))
                    {
                        continue;
                    }
                    match inst {
                        SsaInst::AllocReuse {
                            dst,
                            token,
                            tag,
                            fields,
                            ..
                        } if downgraded_tokens.contains(&token) => {
                            new_insts.push(SsaInst::AllocCon {
                                dst,
                                tag,
                                fields,
                                is_local: false,
                            });
                        }
                        other => new_insts.push(other),
                    }
                }
                bb.insts = new_insts;
                if let Some(&target) = bypass_cond.get(&bi) {
                    bb.term = SsaTerm::Br {
                        target,
                        args: Vec::new(),
                    };
                }
            }
        }

        if func_sites.is_empty() {
            continue;
        }

        // Forward dataflow uniqueness analysis (runs BEFORE insert_perceus_rc inserts any Dup!).
        if optimize {
            let (live_in_opt, live_out_opt) = compute_liveness_bitset(func);
            let mut preds: Vec<Vec<(BlockId, Vec<VReg>)>> = vec![Vec::new(); n];
            for bb in &func.blocks {
                match &bb.term {
                    SsaTerm::Br { target, args } => {
                        if *target < n {
                            preds[*target].push((bb.id, args.clone()));
                        }
                    }
                    SsaTerm::CondBr {
                        then_target,
                        then_args,
                        else_target,
                        else_args,
                        ..
                    } => {
                        if *then_target < n {
                            preds[*then_target].push((bb.id, then_args.clone()));
                        }
                        if *else_target < n {
                            preds[*else_target].push((bb.id, else_args.clone()));
                        }
                    }
                    _ => {}
                }
            }

            let mut unique_in: Vec<Option<BitSet>> = vec![None; n];
            let mut unique_out: Vec<Option<BitSet>> = vec![None; n];
            let mut entry_set = BitSet::with_bits(nbits);
            let entry_unique = summary
                .map(|s| &s.unique_params)
                .unwrap_or(&func.unique_params);
            for &idx in entry_unique {
                if let Some(&r) = func.params.get(idx)
                    && !immortal.contains(r)
                    && !borrowed_vregs.contains(r)
                {
                    entry_set.insert(r);
                }
            }
            unique_in[0] = Some(entry_set);

            let mut meet = BitSet::with_bits(nbits);
            let mut edge_set = BitSet::with_bits(nbits);
            let mut cur = BitSet::with_bits(nbits);
            let mut changed = true;
            while changed {
                changed = false;
                for bb_idx in 0..n {
                    if bb_idx > 0 {
                        let mut has_meet = false;
                        for (pred_id, args) in &preds[bb_idx] {
                            let Some(pred_out) = &unique_out[*pred_id] else {
                                continue;
                            };
                            edge_set.copy_from(pred_out);
                            let succ_live = &live_in_opt[bb_idx];
                            for (pi, &param) in func.blocks[bb_idx].params.iter().enumerate() {
                                edge_set.remove(param);
                                if let Some(&arg) = args.get(pi)
                                    && pred_out.contains(arg)
                                    && !borrowed_vregs.contains(arg)
                                    && !succ_live.contains(arg)
                                    && args.iter().filter(|&&a| a == arg).count() == 1
                                {
                                    edge_set.insert(param);
                                }
                            }
                            if !has_meet {
                                meet.copy_from(&edge_set);
                                has_meet = true;
                            } else {
                                meet.intersect_with(&edge_set);
                            }
                        }
                        if has_meet && unique_in[bb_idx].as_ref() != Some(&meet) {
                            match &mut unique_in[bb_idx] {
                                Some(slot) => slot.copy_from(&meet),
                                slot @ None => *slot = Some(meet.clone()),
                            }
                            changed = true;
                        }
                    }
                    let Some(in_set) = &unique_in[bb_idx] else {
                        continue;
                    };
                    let (_, live_after_bb) =
                        live_after_inst_bitset(&func.blocks[bb_idx], &live_out_opt[bb_idx], nbits);
                    cur.copy_from(in_set);
                    for (ii, inst) in func.blocks[bb_idx].insts.iter().enumerate() {
                        step_uniqueness_inst(
                            inst,
                            &mut cur,
                            &immortal,
                            &borrowed_vregs,
                            Some(&live_after_bb[ii]),
                        );
                    }
                    if unique_out[bb_idx].as_ref() != Some(&cur) {
                        match &mut unique_out[bb_idx] {
                            Some(slot) => slot.copy_from(&cur),
                            slot @ None => *slot = Some(cur.clone()),
                        }
                        changed = true;
                    }
                }
            }

            // Mark safe ReuseSiteInfo entries guaranteed_unique when static uniqueness holds
            // (never for LoadField-derived scrutinees without deep uniqueness proof).
            for bb_idx in 0..n {
                let Some(in_set) = &unique_in[bb_idx] else {
                    continue;
                };
                let bb = &func.blocks[bb_idx];
                let (_, live_after_bb) = live_after_inst_bitset(bb, &live_out_opt[bb_idx], nbits);
                cur.copy_from(in_set);
                for (ii, inst) in bb.insts.iter().enumerate() {
                    if let SsaInst::DropReuse { dst_token, src, .. } = inst
                        && cur.contains(*src)
                        && !live_after_bb[ii].contains(*src)
                        && let Some(site) = func_sites.get_mut(dst_token)
                        && site.parent_scrut.is_none()
                    {
                        site.guaranteed_unique = true;
                    }
                    step_uniqueness_inst(
                        inst,
                        &mut cur,
                        &immortal,
                        &borrowed_vregs,
                        Some(&live_after_bb[ii]),
                    );
                }
            }
        }

        plans.insert(func.name.clone(), func_sites);
    }

    plans
}
