use super::*;

/// Vectorizes pure single-header `bb0 -> bb1 -> body -> bb1` array/bytes loops (ADR 0098).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IvDirection {
    UpByOne,   // iv_next = iv + 1
    DownByOne, // iv_next = iv - 1
}

#[derive(Debug, Clone)]
pub(super) struct ScalarLoopPlan {
    iv_param_idx: usize,
    iv_dir: IvDirection,
    trip_count_vreg: VReg,
    uses_iv_in_reduction: bool,
}

#[derive(Debug, Clone)]
pub(super) struct MatchedScalarLoop {
    entry_args: Vec<VReg>,
    hdr_params: Vec<VReg>,
    body_bb: BlockId,
    back_args: Vec<VReg>,
    iv: VReg,
    limit: VReg,
    iv_dir: IvDirection,
    iv_idx: usize,
    iv_next_vreg: VReg,
    is_inv_param: Vec<bool>,
    red_params: Vec<(usize, SimdReduceKind, PrimOp, VReg)>,
    inv_vregs: BTreeSet<VReg>,
}

#[derive(Debug, Clone)]
pub(super) struct VerifiedVectorLoop {
    matched: MatchedScalarLoop,
    has_mem_op: bool,
    uses_iv_in_reduction: bool,
    read_arrays: Vec<(VReg, bool)>,
    write_arrays: Vec<(VReg, bool)>,
    elem: SimdElem,
    lanes: i64,
}

/// Entry point: matches a scalar counted loop, verifies vectorizability, and emits SIMD IR.
pub fn vectorize_loops_ssa(func: &mut SsaFunc, width: SimdWidth, _stats: &mut OptimizationStats) {
    let Some(matched) = match_scalar_counted_loop(func) else {
        return;
    };
    let Some(plan) = verify_vectorizable_loop(func, matched, width) else {
        return;
    };
    emit_vector_loop(func, plan, width);
}

/// Stage 1: extracts canonical single-header counted-loop structure and induction/reduction roles.
pub(super) fn match_scalar_counted_loop(func: &SsaFunc) -> Option<MatchedScalarLoop> {
    if func.blocks.len() < 3 || func.ret_type == ValType::SmallInt {
        return None;
    }
    if func.vreg_types.contains(&ValType::SmallInt) {
        return None;
    }
    let SsaTerm::Br {
        target: 1,
        args: entry_args,
    } = func.blocks[0].term.clone()
    else {
        return None;
    };
    let hdr_params = func.blocks[1].params.clone();
    if entry_args.len() != hdr_params.len() || hdr_params.is_empty() {
        return None;
    }
    let SsaTerm::CondBr {
        cond,
        then_target,
        then_args,
        else_target,
        else_args,
    } = func.blocks[1].term.clone()
    else {
        return None;
    };
    if !then_args.is_empty() || !else_args.is_empty() {
        return None;
    }
    let (body_bb, exit_bb, continue_on_then) = if then_target > 1
        && then_target < func.blocks.len()
        && matches!(func.blocks[then_target].term, SsaTerm::Br { target: 1, .. })
    {
        (then_target, else_target, true)
    } else if else_target > 1
        && else_target < func.blocks.len()
        && matches!(func.blocks[else_target].term, SsaTerm::Br { target: 1, .. })
    {
        (else_target, then_target, false)
    } else {
        return None;
    };
    if body_bb == exit_bb {
        return None;
    }
    let SsaTerm::Br {
        target: 1,
        args: back_args,
    } = func.blocks[body_bb].term.clone()
    else {
        return None;
    };
    if back_args.len() != hdr_params.len() {
        return None;
    }
    // Ensure single backedge to bb1.
    for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
        if idx != body_bb && term_targets(&bb.term).contains(&1) {
            return None;
        }
    }

    // Collect constants defined in bb0, bb1, body_bb.
    let mut const_ints: BTreeMap<VReg, i64> = BTreeMap::new();
    for bb_idx in [0, 1, body_bb] {
        for inst in &func.blocks[bb_idx].insts {
            if let SsaInst::ConstInt { dst, val } = inst {
                const_ints.insert(*dst, *val);
            }
        }
    }

    // Identify induction condition in bb1:
    // - UpByOne: `iv < limit` (continue_on_then == true)
    // - DownByOne: `iv == 0` (continue_on_then == false) or `iv > 0` (continue_on_then == true)
    let (iv, limit, iv_dir) = func.blocks[1].insts.iter().rev().find_map(|inst| {
        if let SsaInst::BinOp {
            dst, op, lhs, rhs, ..
        } = inst
            && *dst == cond
        {
            match (op, continue_on_then) {
                (PrimOp::Lt, true) if hdr_params.contains(lhs) => {
                    Some((*lhs, *rhs, IvDirection::UpByOne))
                }
                (PrimOp::Eq, false) => {
                    if hdr_params.contains(lhs) && const_ints.get(rhs) == Some(&0) {
                        Some((*lhs, *rhs, IvDirection::DownByOne))
                    } else if hdr_params.contains(rhs) && const_ints.get(lhs) == Some(&0) {
                        Some((*rhs, *lhs, IvDirection::DownByOne))
                    } else {
                        None
                    }
                }
                (PrimOp::Gt, true)
                    if hdr_params.contains(lhs) && const_ints.get(rhs) == Some(&0) =>
                {
                    Some((*lhs, *rhs, IvDirection::DownByOne))
                }
                _ => None,
            }
        } else {
            None
        }
    })?;

    // Check loop-carried parameters: invariant, induction variable (+1 / -1), or reduction.
    let mut iv_idx = None;
    let mut is_inv_param = vec![false; hdr_params.len()];
    let mut red_params: Vec<(usize, SimdReduceKind, PrimOp, VReg)> = Vec::new();
    let mut iv_next_vreg = None;

    for (i, &hp) in hdr_params.iter().enumerate() {
        let ba = back_args[i];
        if ba == hp {
            is_inv_param[i] = true;
            continue;
        }
        if hp == iv {
            let found_step = func.blocks[body_bb].insts.iter().find_map(|inst| {
                if let SsaInst::BinOp {
                    dst, op, lhs, rhs, ..
                } = inst
                    && *dst == ba
                {
                    match (iv_dir, op) {
                        (IvDirection::UpByOne, PrimOp::Add) => {
                            if *lhs == iv && const_ints.get(rhs) == Some(&1) {
                                return Some(*dst);
                            }
                            if *rhs == iv && const_ints.get(lhs) == Some(&1) {
                                return Some(*dst);
                            }
                        }
                        (IvDirection::DownByOne, PrimOp::Sub)
                            if *lhs == iv && const_ints.get(rhs) == Some(&1) =>
                        {
                            return Some(*dst);
                        }
                        _ => {}
                    }
                }
                None
            });
            if let Some(next_v) = found_step {
                iv_idx = Some(i);
                iv_next_vreg = Some(next_v);
                continue;
            }
            return None;
        }
        // Check reduction accumulator: acc_next = op(acc, val) or op(val, acc).
        let found_red = func.blocks[body_bb].insts.iter().find_map(|inst| {
            if let SsaInst::BinOp {
                dst, op, lhs, rhs, ..
            } = inst
                && *dst == ba
            {
                let rk = match op {
                    PrimOp::Add => SimdReduceKind::Add,
                    PrimOp::BitAnd => SimdReduceKind::BitAnd,
                    PrimOp::BitOr => SimdReduceKind::BitOr,
                    PrimOp::BitXor => SimdReduceKind::BitXor,
                    _ => return None,
                };
                if *lhs == hp && *rhs != hp {
                    return Some((rk, *op, *rhs));
                }
                if *rhs == hp && *lhs != hp {
                    return Some((rk, *op, *lhs));
                }
            }
            None
        });
        if let Some((rk, pop, rhs_val)) = found_red {
            red_params.push((i, rk, pop, rhs_val));
        } else {
            return None;
        }
    }

    let (Some(iv_idx), Some(iv_next_vreg)) = (iv_idx, iv_next_vreg) else {
        return None;
    };

    // Check `limit` is loop-invariant (or constant 0 for DownByOne).
    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
        }
    }
    for (i, &hp) in hdr_params.iter().enumerate() {
        if is_inv_param[i] {
            inv_vregs.insert(hp);
        }
    }
    if iv_dir == IvDirection::UpByOne && !inv_vregs.contains(&limit) {
        return None;
    }
    Some(MatchedScalarLoop {
        entry_args,
        hdr_params,
        body_bb,
        back_args,
        iv,
        limit,
        iv_dir,
        iv_idx,
        iv_next_vreg,
        is_inv_param,
        red_params,
        inv_vregs,
    })
}

/// Stage 2: checks memory-access uniformity, purity, and reduction-accumulator isolation.
pub(super) fn verify_vectorizable_loop(
    func: &SsaFunc,
    matched: MatchedScalarLoop,
    width: SimdWidth,
) -> Option<VerifiedVectorLoop> {
    let MatchedScalarLoop {
        ref hdr_params,
        body_bb,
        ref back_args,
        iv,
        iv_dir,
        iv_next_vreg,
        ref red_params,
        ref inv_vregs,
        ..
    } = matched;
    // Check all instructions in bb1 and body_bb are safe and determine element type.
    let mut has_mem_op = false;
    let mut uses_iv_in_reduction = false;
    let mut read_arrays: Vec<(VReg, bool)> = Vec::new(); // (arr, is_bytes)
    let mut write_arrays: Vec<(VReg, bool)> = Vec::new();
    let mut elem_kind: Option<SimdElem> = None;

    for bb_idx in [1, body_bb] {
        for inst in &func.blocks[bb_idx].insts {
            match inst {
                SsaInst::ConstInt { .. }
                | SsaInst::ConstBool { .. }
                | SsaInst::Copy { .. }
                | SsaInst::Dup { .. }
                | SsaInst::Drop { .. } => {}
                SsaInst::BinOp { op, lhs, rhs, .. } => match op {
                    PrimOp::ArrayGet | PrimOp::BytesGet => {
                        if iv_dir != IvDirection::UpByOne || !inv_vregs.contains(lhs) || *rhs != iv
                        {
                            return None;
                        }
                        let is_bytes = *op == PrimOp::BytesGet;
                        let e = if is_bytes {
                            SimdElem::I8
                        } else {
                            SimdElem::I64
                        };
                        if let Some(prev) = elem_kind
                            && prev != e
                        {
                            return None;
                        }
                        elem_kind = Some(e);
                        has_mem_op = true;
                        read_arrays.push((*lhs, is_bytes));
                    }
                    PrimOp::Add
                    | PrimOp::Sub
                    | PrimOp::Mul
                    | PrimOp::BitAnd
                    | PrimOp::BitOr
                    | PrimOp::BitXor => {
                        if elem_kind == Some(SimdElem::F64) {
                            return None;
                        }
                        if bb_idx == body_bb
                            && inst_dst(inst) != Some(iv_next_vreg)
                            && (*lhs == iv || *rhs == iv)
                        {
                            uses_iv_in_reduction = true;
                        }
                    }
                    PrimOp::Lt | PrimOp::Eq | PrimOp::Gt if bb_idx == 1 => {}
                    _ => return None,
                },
                SsaInst::TriOp { op, arg0, arg1, .. }
                    if matches!(op, PrimOp::ArraySet | PrimOp::BytesSet) =>
                {
                    if iv_dir != IvDirection::UpByOne || !inv_vregs.contains(arg0) || *arg1 != iv {
                        return None;
                    }
                    let is_bytes = *op == PrimOp::BytesSet;
                    let e = if is_bytes {
                        SimdElem::I8
                    } else {
                        SimdElem::I64
                    };
                    if let Some(prev) = elem_kind
                        && prev != e
                    {
                        return None;
                    }
                    elem_kind = Some(e);
                    has_mem_op = true;
                    write_arrays.push((*arg0, is_bytes));
                }
                _ => return None,
            }
        }
    }

    if has_mem_op && uses_iv_in_reduction {
        return None;
    }
    if !has_mem_op && red_params.is_empty() {
        return None;
    }
    let elem = elem_kind.unwrap_or(SimdElem::I64);
    let lanes: i64 = match (width, elem) {
        (SimdWidth::W128, SimdElem::I64 | SimdElem::F64) => 2,
        (SimdWidth::W128, SimdElem::I32) => 4,
        (SimdWidth::W128, SimdElem::I8) => 16,
        (SimdWidth::W256, SimdElem::I64 | SimdElem::F64) => 4,
        (SimdWidth::W256, SimdElem::I32) => 8,
        (SimdWidth::W256, SimdElem::I8) => 32,
    };

    // Ensure reduction accumulators are only used in their own update and not read/written elsewhere.
    let red_dsts: BTreeSet<VReg> = red_params.iter().map(|&(idx, ..)| back_args[idx]).collect();
    let red_hp_set: BTreeSet<VReg> = red_params
        .iter()
        .map(|&(idx, ..)| hdr_params[idx])
        .collect();
    for inst in &func.blocks[1].insts {
        let mut uses_red = false;
        for_each_inst_input(inst, |u| {
            if red_hp_set.contains(&u) {
                uses_red = true;
            }
        });
        if uses_red {
            return None;
        }
    }
    for inst in &func.blocks[body_bb].insts {
        let is_red_update = inst_dst(inst).is_some_and(|d| red_dsts.contains(&d));
        if !is_red_update {
            let mut uses_red = false;
            for_each_inst_input(inst, |u| {
                if red_hp_set.contains(&u) {
                    uses_red = true;
                }
            });
            if uses_red {
                return None;
            }
        }
    }
    Some(VerifiedVectorLoop {
        matched,
        has_mem_op,
        uses_iv_in_reduction,
        read_arrays,
        write_arrays,
        elem,
        lanes,
    })
}

/// Stage 3: emits the runtime-guarded SIMD loop, tail scalar fallback, and block rewiring.
pub(super) fn emit_vector_loop(func: &mut SsaFunc, plan: VerifiedVectorLoop, width: SimdWidth) {
    let VerifiedVectorLoop {
        matched:
            MatchedScalarLoop {
                entry_args,
                hdr_params,
                body_bb,
                back_args,
                iv,
                limit,
                iv_dir,
                iv_idx,
                iv_next_vreg,
                is_inv_param,
                red_params,
                inv_vregs: _,
            },
        has_mem_op,
        uses_iv_in_reduction,
        read_arrays,
        write_arrays,
        elem,
        lanes,
    } = plan;
    // Allocate helper for fresh VRegs.
    let mut next_vreg = func.num_vregs;
    let mut fresh = || {
        let v = next_vreg;
        next_vreg += 1;
        v
    };

    // 1. Preheader (bb0): bounds checks + non-overlap checks.
    let mut cond_regs: Vec<VReg> = Vec::new();
    let zero_v = fresh();
    func.blocks[0].insts.push(SsaInst::ConstInt {
        dst: zero_v,
        val: 0,
    });
    let iv_nonneg = fresh();
    func.blocks[0].insts.push(SsaInst::BinOp {
        dst: iv_nonneg,
        op: PrimOp::Ge,
        kind: IntKind::Unresolved,
        lhs: entry_args[iv_idx],
        rhs: zero_v,
    });
    cond_regs.push(iv_nonneg);

    let mut seen_arrs: BTreeSet<(VReg, bool)> = BTreeSet::new();
    for &(arr, is_bytes) in read_arrays.iter().chain(write_arrays.iter()) {
        if !seen_arrs.insert((arr, is_bytes)) {
            continue;
        }
        let len_v = fresh();
        func.blocks[0].insts.push(SsaInst::UnOp {
            dst: len_v,
            op: if is_bytes {
                PrimOp::BytesLen
            } else {
                PrimOp::ArrayLen
            },
            kind: IntKind::Unresolved,
            arg: arr,
        });
        let ok_v = fresh();
        func.blocks[0].insts.push(SsaInst::BinOp {
            dst: ok_v,
            op: PrimOp::Le,
            kind: IntKind::Unresolved,
            lhs: limit,
            rhs: len_v,
        });
        cond_regs.push(ok_v);
    }

    for &(w_arr, _) in &write_arrays {
        for &(r_arr, _) in &read_arrays {
            let ne_v = fresh();
            func.blocks[0].insts.push(SsaInst::BinOp {
                dst: ne_v,
                op: PrimOp::Ne,
                kind: IntKind::Unresolved,
                lhs: w_arr,
                rhs: r_arr,
            });
            cond_regs.push(ne_v);
        }
    }

    let vec_limit = if let Some(pos) = hdr_params.iter().position(|&h| h == limit) {
        entry_args[pos]
    } else {
        limit
    };
    let scalar_plan = if !has_mem_op {
        let trip_count_vreg = match iv_dir {
            IvDirection::UpByOne => {
                let tc = fresh();
                func.blocks[0].insts.push(SsaInst::BinOp {
                    dst: tc,
                    op: PrimOp::Sub,
                    kind: IntKind::Unresolved,
                    lhs: vec_limit,
                    rhs: entry_args[iv_idx],
                });
                tc
            }
            IvDirection::DownByOne => entry_args[iv_idx],
        };
        let lanes_c = fresh();
        func.blocks[0].insts.push(SsaInst::ConstInt {
            dst: lanes_c,
            val: lanes,
        });
        let enough_iters = fresh();
        func.blocks[0].insts.push(SsaInst::BinOp {
            dst: enough_iters,
            op: PrimOp::Ge,
            kind: IntKind::Unresolved,
            lhs: trip_count_vreg,
            rhs: lanes_c,
        });
        cond_regs.push(enough_iters);
        Some(ScalarLoopPlan {
            iv_param_idx: iv_idx,
            iv_dir,
            trip_count_vreg,
            uses_iv_in_reduction,
        })
    } else {
        None
    };
    let _ = scalar_plan.as_ref().map(|p| {
        (
            p.iv_param_idx,
            p.iv_dir,
            p.trip_count_vreg,
            p.uses_iv_in_reduction,
        )
    });

    let mut can_vec = cond_regs[0];
    for &c in &cond_regs[1..] {
        let combined = fresh();
        func.blocks[0].insts.push(SsaInst::BinOp {
            dst: combined,
            op: PrimOp::BitAnd,
            kind: IntKind::Unresolved,
            lhs: can_vec,
            rhs: c,
        });
        can_vec = combined;
    }

    let bb_vec_pre_id = func.blocks.len();
    let bb_vec_hdr_id = bb_vec_pre_id + 1;
    let bb_vec_body_id = bb_vec_pre_id + 2;
    let bb_vec_exit_id = bb_vec_pre_id + 3;

    // Update bb0 terminator: if can_vec -> bb_vec_pre else -> bb1 (scalar fallback).
    func.blocks[0].term = SsaTerm::CondBr {
        cond: can_vec,
        then_target: bb_vec_pre_id,
        then_args: Vec::new(),
        else_target: 1,
        else_args: entry_args.clone(),
    };

    // 2. bb_vec_pre: initialize vector reduction accumulators (and vec_iv if used in reduction).
    let mut pre_insts = Vec::new();
    let mut vec_acc_inits = Vec::new();
    for &(_, rk, _, _) in &red_params {
        let id_scalar = fresh();
        pre_insts.push(SsaInst::ConstInt {
            dst: id_scalar,
            val: match rk {
                SimdReduceKind::BitAnd => -1,
                _ => 0,
            },
        });
        let vec_init = fresh();
        pre_insts.push(SsaInst::SimdSplat {
            dst: vec_init,
            width,
            elem,
            scalar: id_scalar,
        });
        vec_acc_inits.push(vec_init);
    }
    let mut pre_args = vec![entry_args[iv_idx]];
    pre_args.extend(vec_acc_inits);
    if uses_iv_in_reduction {
        let splat_iv0 = fresh();
        pre_insts.push(SsaInst::SimdSplat {
            dst: splat_iv0,
            width,
            elem,
            scalar: entry_args[iv_idx],
        });
        let iota = fresh();
        pre_insts.push(SsaInst::SimdIota {
            dst: iota,
            width,
            elem,
        });
        let vec_iv_init = fresh();
        pre_insts.push(SsaInst::SimdBinOp {
            dst: vec_iv_init,
            width,
            elem,
            op: match iv_dir {
                IvDirection::UpByOne => SimdBinOpKind::Add,
                IvDirection::DownByOne => SimdBinOpKind::Sub,
            },
            lhs: splat_iv0,
            rhs: iota,
        });
        pre_args.push(vec_iv_init);
    }
    let bb_vec_pre = SsaBlock {
        id: bb_vec_pre_id,
        params: Vec::new(),
        insts: pre_insts,
        term: SsaTerm::Br {
            target: bb_vec_hdr_id,
            args: pre_args,
        },
    };

    // 3. bb_vec_hdr(iv_vec, vec_acc..., [vec_iv]): check remaining >= W.
    let iv_vec = fresh();
    let mut hdr_vec_params = vec![iv_vec];
    let mut vec_acc_params = Vec::new();
    for _ in &red_params {
        let vp = fresh();
        hdr_vec_params.push(vp);
        vec_acc_params.push(vp);
    }
    let vec_iv_param = if uses_iv_in_reduction {
        let viv = fresh();
        hdr_vec_params.push(viv);
        Some(viv)
    } else {
        None
    };
    let w_const = fresh();
    let iv_step = fresh();
    let has_vec = fresh();
    let (hdr_insts, iv_next_hdr) = match iv_dir {
        IvDirection::UpByOne => (
            vec![
                SsaInst::ConstInt {
                    dst: w_const,
                    val: lanes,
                },
                SsaInst::BinOp {
                    dst: iv_step,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: iv_vec,
                    rhs: w_const,
                },
                SsaInst::BinOp {
                    dst: has_vec,
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    lhs: iv_step,
                    rhs: vec_limit,
                },
            ],
            iv_step,
        ),
        IvDirection::DownByOne => (
            vec![
                SsaInst::ConstInt {
                    dst: w_const,
                    val: lanes,
                },
                SsaInst::BinOp {
                    dst: iv_step,
                    op: PrimOp::Sub,
                    kind: IntKind::Unresolved,
                    lhs: iv_vec,
                    rhs: w_const,
                },
                SsaInst::BinOp {
                    dst: has_vec,
                    op: PrimOp::Ge,
                    kind: IntKind::Unresolved,
                    lhs: iv_vec,
                    rhs: w_const,
                },
            ],
            iv_step,
        ),
    };
    let bb_vec_hdr = SsaBlock {
        id: bb_vec_hdr_id,
        params: hdr_vec_params,
        insts: hdr_insts,
        term: SsaTerm::CondBr {
            cond: has_vec,
            then_target: bb_vec_body_id,
            then_args: Vec::new(),
            else_target: bb_vec_exit_id,
            else_args: Vec::new(),
        },
    };

    // 4. bb_vec_body: vectorize instructions of body_bb.
    // Map scalar vregs to vector vregs inside bb_vec_body.
    let mut vec_insts = Vec::new();
    let mut s2v: BTreeMap<VReg, VReg> = BTreeMap::new();
    let mut inv_scalar_map: BTreeMap<VReg, VReg> = BTreeMap::new();
    for (i, &hp) in hdr_params.iter().enumerate() {
        if is_inv_param[i] {
            inv_scalar_map.insert(hp, entry_args[i]);
        }
    }
    for (ri, &(param_idx, _, _, _)) in red_params.iter().enumerate() {
        s2v.insert(hdr_params[param_idx], vec_acc_params[ri]);
    }
    if let Some(viv) = vec_iv_param {
        s2v.insert(iv, viv);
    }

    let get_or_splat = |v: VReg,
                        s2v: &mut BTreeMap<VReg, VReg>,
                        vec_insts: &mut Vec<SsaInst>,
                        fresh: &mut dyn FnMut() -> VReg|
     -> VReg {
        if let Some(&vv) = s2v.get(&v) {
            return vv;
        }
        let sv = inv_scalar_map.get(&v).copied().unwrap_or(v);
        let vv = fresh();
        vec_insts.push(SsaInst::SimdSplat {
            dst: vv,
            width,
            elem,
            scalar: sv,
        });
        s2v.insert(v, vv);
        vv
    };

    let body_insts = func.blocks[body_bb].insts.clone();
    for inst in &body_insts {
        match inst {
            SsaInst::ConstInt { dst, val } => {
                let sc = fresh();
                vec_insts.push(SsaInst::ConstInt { dst: sc, val: *val });
                let vv = fresh();
                vec_insts.push(SsaInst::SimdSplat {
                    dst: vv,
                    width,
                    elem,
                    scalar: sc,
                });
                s2v.insert(*dst, vv);
            }
            SsaInst::Copy { dst, src } => {
                let vv = get_or_splat(*src, &mut s2v, &mut vec_insts, &mut fresh);
                s2v.insert(*dst, vv);
            }
            SsaInst::Dup { .. } | SsaInst::Drop { .. } => {}
            SsaInst::BinOp {
                dst, op, lhs, rhs, ..
            } => {
                if *dst == iv_next_vreg {
                    continue;
                }
                match op {
                    PrimOp::ArrayGet | PrimOp::BytesGet => {
                        let base = inv_scalar_map.get(lhs).copied().unwrap_or(*lhs);
                        let vv = fresh();
                        vec_insts.push(SsaInst::SimdLoad {
                            dst: vv,
                            width,
                            elem,
                            base_ptr: base,
                            index: iv_vec,
                            header_bytes: 16,
                        });
                        s2v.insert(*dst, vv);
                    }
                    PrimOp::Add
                    | PrimOp::Sub
                    | PrimOp::Mul
                    | PrimOp::BitAnd
                    | PrimOp::BitOr
                    | PrimOp::BitXor => {
                        let vl = get_or_splat(*lhs, &mut s2v, &mut vec_insts, &mut fresh);
                        let vr = get_or_splat(*rhs, &mut s2v, &mut vec_insts, &mut fresh);
                        let sop = match op {
                            PrimOp::Add => SimdBinOpKind::Add,
                            PrimOp::Sub => SimdBinOpKind::Sub,
                            PrimOp::Mul => SimdBinOpKind::Mul,
                            PrimOp::BitAnd => SimdBinOpKind::BitAnd,
                            PrimOp::BitOr => SimdBinOpKind::BitOr,
                            PrimOp::BitXor => SimdBinOpKind::BitXor,
                            _ => unreachable!(),
                        };
                        let vv = fresh();
                        vec_insts.push(SsaInst::SimdBinOp {
                            dst: vv,
                            width,
                            elem,
                            op: sop,
                            lhs: vl,
                            rhs: vr,
                        });
                        s2v.insert(*dst, vv);
                    }
                    _ => {}
                }
            }
            SsaInst::TriOp {
                op: PrimOp::ArraySet | PrimOp::BytesSet,
                arg0,
                arg2,
                ..
            } => {
                let base = inv_scalar_map.get(arg0).copied().unwrap_or(*arg0);
                let vv = get_or_splat(*arg2, &mut s2v, &mut vec_insts, &mut fresh);
                vec_insts.push(SsaInst::SimdStore {
                    width,
                    elem,
                    base_ptr: base,
                    index: iv_vec,
                    header_bytes: 16,
                    val: vv,
                });
            }
            _ => {}
        }
    }

    let mut back_vec_args = vec![iv_next_hdr];
    for &(param_idx, ..) in &red_params {
        let next_v = s2v
            .get(&back_args[param_idx])
            .copied()
            .unwrap_or(vec_acc_params[0]);
        back_vec_args.push(next_v);
    }
    if let Some(viv) = vec_iv_param {
        let w_splat = fresh();
        vec_insts.push(SsaInst::SimdSplat {
            dst: w_splat,
            width,
            elem,
            scalar: w_const,
        });
        let vec_iv_next = fresh();
        vec_insts.push(SsaInst::SimdBinOp {
            dst: vec_iv_next,
            width,
            elem,
            op: match iv_dir {
                IvDirection::UpByOne => SimdBinOpKind::Add,
                IvDirection::DownByOne => SimdBinOpKind::Sub,
            },
            lhs: viv,
            rhs: w_splat,
        });
        back_vec_args.push(vec_iv_next);
    }
    let bb_vec_body = SsaBlock {
        id: bb_vec_body_id,
        params: Vec::new(),
        insts: vec_insts,
        term: SsaTerm::Br {
            target: bb_vec_hdr_id,
            args: back_vec_args,
        },
    };

    // 5. bb_vec_exit: reduce vector accumulators and branch to scalar epilogue (bb1).
    let mut exit_insts = Vec::new();
    let mut epilogue_args = entry_args.clone();
    epilogue_args[iv_idx] = iv_vec;
    for (ri, &(param_idx, rk, pop, _)) in red_params.iter().enumerate() {
        let reduced = fresh();
        exit_insts.push(SsaInst::SimdReduce {
            dst: reduced,
            width,
            elem,
            op: rk,
            vec: vec_acc_params[ri],
        });
        let merged = fresh();
        exit_insts.push(SsaInst::BinOp {
            dst: merged,
            op: pop,
            kind: IntKind::Unresolved,
            lhs: entry_args[param_idx],
            rhs: reduced,
        });
        epilogue_args[param_idx] = merged;
    }
    let bb_vec_exit = SsaBlock {
        id: bb_vec_exit_id,
        params: Vec::new(),
        insts: exit_insts,
        term: SsaTerm::Br {
            target: 1,
            args: epilogue_args,
        },
    };

    func.blocks.push(bb_vec_pre);
    func.blocks.push(bb_vec_hdr);
    func.blocks.push(bb_vec_body);
    func.blocks.push(bb_vec_exit);
    func.num_vregs = next_vreg;
}
