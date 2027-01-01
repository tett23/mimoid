pub mod aarch64;
pub mod coff;
pub mod elf;
pub mod linker;
pub mod macho;
pub mod x86_64;

use mimoid_ir::NativeCodeMetrics;
use mimoid_ir::builtins::ValType;
pub use mimoid_ir::cycle_rt::{CYCLE_STATE_BYTES, CycleWord};
use mimoid_ir::mcore::{LowerError, PrimOp};
use mimoid_ir::mssa::{
    BlockId, CAF_CELL_BYTES, ConcurrencyMode, RuntimeFailure, SsaFunc, SsaInst, SsaProgram,
    SsaTerm, TAG_BIGINT, VReg, caf_entry_name, program_has_candidates, program_has_exceptions,
    program_has_mut_ops, program_unshares_arrays,
};
use mimoid_ir::profiler::{NativeArtifactProfile, NativeSymbolCategories};
use mimoid_ir::sym::{BitSet, RefSymTable, SymMap};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple};
use std::collections::{BTreeMap, BTreeSet};

/// The runtime function of `ArrayUnshare` (root ADR 0316), only in programs that use it.
pub(crate) const ARRAY_UNSHARE_SYM: &str = "__mimoid_array_unshare";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegLoc {
    Reg(u8),
    Stack(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct RegAllocConfig<'a> {
    pub caller_saved: &'a [u8],
    pub callee_saved: &'a [u8],
    pub direct_tail_arg_limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegAllocPlan {
    pub locs: Vec<RegLoc>,
    pub used_callee: Vec<u8>,
    pub spill_count: usize,
    pub intervals: Vec<(usize, usize)>,
}

pub(crate) fn inst_defs_uses(
    inst: &SsaInst,
    vreg_types: &[ValType],
) -> (Option<VReg>, Vec<VReg>, Vec<VReg>, bool) {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. }
        | SsaInst::CafRef { dst, .. }
        | SsaInst::BigIntLit { dst, .. }
        | SsaInst::ConstFloat { dst, .. }
        | SsaInst::ConstTaggedInt { dst, .. } => (Some(*dst), Vec::new(), Vec::new(), false),
        SsaInst::HostOpaqueLit { dst, .. } => (Some(*dst), Vec::new(), Vec::new(), true),
        SsaInst::HostCall { dst, args, .. } => (Some(*dst), args.clone(), Vec::new(), true),
        SsaInst::UnOp { dst, op, arg, .. } => {
            let is_call = matches!(
                op,
                PrimOp::CharToStr
                    | PrimOp::IntToStr
                    | PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::ArrayUnshare
                    | PrimOp::BytesNew
                    | PrimOp::ExactNew
            );
            (Some(*dst), vec![*arg], Vec::new(), is_call)
        }
        SsaInst::TriOp {
            dst,
            op,
            arg0,
            arg1,
            arg2,
        } => (
            Some(*dst),
            vec![*arg0, *arg1, *arg2],
            Vec::new(),
            *op != PrimOp::ExactSetWord,
        ),
        SsaInst::BytesCopy {
            dst,
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
        } => (
            Some(*dst),
            vec![*dst_bytes, *dst_off, *src_bytes, *src_off, *len],
            Vec::new(),
            true,
        ),
        SsaInst::BytesFill {
            dst,
            dst_bytes,
            off,
            len,
            byte_val,
        } => (
            Some(*dst),
            vec![*dst_bytes, *off, *len, *byte_val],
            Vec::new(),
            true,
        ),
        SsaInst::LoadTag { dst, src: arg }
        | SsaInst::LoadField { dst, src: arg, .. }
        | SsaInst::ClosureFlags { dst, closure: arg }
        | SsaInst::Copy { dst, src: arg }
        | SsaInst::UnboxInt { dst, src: arg }
        | SsaInst::UnboxF64 { dst, src: arg }
        | SsaInst::DecodeBits { dst, src: arg }
        | SsaInst::TagImm63 { dst, src: arg }
        | SsaInst::UntagImm63 { dst, src: arg } => (Some(*dst), vec![*arg], Vec::new(), false),
        SsaInst::SimdSplat { scalar, .. } => (None, vec![*scalar], Vec::new(), false),
        SsaInst::SimdIota { .. } => (None, Vec::new(), Vec::new(), false),
        SsaInst::SimdLoad {
            base_ptr, index, ..
        }
        | SsaInst::SimdStore {
            base_ptr, index, ..
        } => (None, vec![*base_ptr, *index], Vec::new(), false),
        SsaInst::SimdBinOp { .. } => (None, Vec::new(), Vec::new(), false),
        SsaInst::SimdReduce { dst, .. } | SsaInst::SimdExtractLane { dst, .. } => {
            (Some(*dst), Vec::new(), Vec::new(), false)
        }
        SsaInst::BoxInt { dst, src: arg } | SsaInst::BoxF64 { dst, src: arg } => {
            (Some(*dst), vec![*arg], Vec::new(), true)
        }
        SsaInst::ExcCheck { dst } | SsaInst::ExcTake { dst } => {
            (Some(*dst), Vec::new(), Vec::new(), false)
        }
        SsaInst::ExcThrow { val } => (None, vec![*val], Vec::new(), false),
        SsaInst::Safepoint => (None, Vec::new(), Vec::new(), false),
        SsaInst::AllocThunk { dst, captures, .. } => {
            (Some(*dst), Vec::new(), captures.clone(), true)
        }
        SsaInst::Force { dst, src } => (Some(*dst), vec![*src], Vec::new(), true),
        SsaInst::ThunkYield {
            dst,
            thunk_self,
            child,
            ..
        } => (Some(*dst), vec![*thunk_self, *child], Vec::new(), true),
        SsaInst::StoreField { obj, val, .. } => (None, vec![*obj, *val], Vec::new(), false),
        SsaInst::MakeImmortal { obj } => (None, vec![*obj], Vec::new(), false),
        SsaInst::MakeCyclic { obj } => (None, vec![*obj], Vec::new(), true),
        SsaInst::DropReuse { dst_token, src, .. } => {
            (Some(*dst_token), vec![*src], Vec::new(), true)
        }
        SsaInst::BinOp {
            dst, op, lhs, rhs, ..
        } => {
            let is_call = matches!(
                op,
                PrimOp::Append
                    | PrimOp::StrEq
                    | PrimOp::RefSet
                    | PrimOp::ArrayNew
                    | PrimOp::ArrayGet
                    | PrimOp::ExactToStr
            );
            (Some(*dst), vec![*lhs, *rhs], Vec::new(), is_call)
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => (
            Some(*dst),
            vec![*cond, *then_val, *else_val],
            Vec::new(),
            false,
        ),
        SsaInst::AllocCon { dst, fields, .. } => (Some(*dst), Vec::new(), fields.clone(), true),
        SsaInst::AllocReuse {
            dst, token, fields, ..
        } => (Some(*dst), vec![*token], fields.clone(), true),
        SsaInst::Dup { src } | SsaInst::Drop { src } => {
            if !vreg_types
                .get(*src)
                .copied()
                .is_some_and(ValType::may_be_heap_ptr)
            {
                (None, Vec::new(), Vec::new(), false)
            } else {
                (None, vec![*src], Vec::new(), true)
            }
        }
        SsaInst::Call { dst, args, .. } => (Some(*dst), args.clone(), Vec::new(), true),
        SsaInst::MakeClosure { dst, captures, .. }
        | SsaInst::MakeBounceClosure { dst, captures, .. } => {
            (Some(*dst), Vec::new(), captures.clone(), true)
        }
        SsaInst::ApplyClosure { dst, closure, args }
        | SsaInst::ApplyClosureStep { dst, closure, args } => {
            (Some(*dst), vec![*closure], args.clone(), true)
        }
        SsaInst::ApplyBounce { dst, bounce } => (Some(*dst), vec![*bounce], Vec::new(), true),
        SsaInst::Builtin { dst, name, args } => {
            let is_call = matches!(
                name.as_str(),
                "List.length" | "List.reverse" | "List.range" | "List.isEmpty"
            );
            (Some(*dst), args.clone(), Vec::new(), is_call)
        }
    }
}

pub(crate) fn term_uses_succs(
    term: &SsaTerm,
    direct_tail_arg_limit: usize,
) -> (Vec<VReg>, Vec<VReg>, Vec<BlockId>, bool) {
    match term {
        SsaTerm::Return { val } => (vec![*val], Vec::new(), Vec::new(), false),
        SsaTerm::TailCall { args, .. } => (
            args.clone(),
            Vec::new(),
            Vec::new(),
            args.len() > direct_tail_arg_limit,
        ),
        SsaTerm::TailApplyClosure { closure, args } => {
            (vec![*closure], args.clone(), Vec::new(), true)
        }
        SsaTerm::Br { target, args } => (args.clone(), Vec::new(), vec![*target], false),
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let mut uses = vec![*cond];
            uses.extend_from_slice(then_args);
            uses.extend_from_slice(else_args);
            (uses, Vec::new(), vec![*then_target, *else_target], false)
        }
        SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => (Vec::new(), Vec::new(), Vec::new(), false),
    }
}

/// Allocates physical registers or spill indices for an `SsaFunc` via backward CFG liveness
/// and call-crossing-aware linear scan.
#[must_use]
pub fn allocate_linear_scan(func: &SsaFunc, cfg: &RegAllocConfig<'_>) -> RegAllocPlan {
    allocate_linear_scan_excluding(func, cfg, &[])
}

/// Allocates physical registers or spill indices while skipping vregs marked in `skip_vregs`
/// (such as immediate-absorbed `ConstInt`s that are never materialized into registers).
#[must_use]
pub(crate) fn allocate_linear_scan_excluding(
    func: &SsaFunc,
    cfg: &RegAllocConfig<'_>,
    skip_vregs: &[bool],
) -> RegAllocPlan {
    let n = func.num_vregs;
    if n == 0 {
        return RegAllocPlan {
            locs: Vec::new(),
            used_callee: Vec::new(),
            spill_count: 0,
            intervals: Vec::new(),
        };
    }

    let nb = func.blocks.len();
    let mut blk_uses: Vec<BitSet> = vec![BitSet::with_bits(n); nb];
    let mut blk_defs: Vec<BitSet> = vec![BitSet::with_bits(n); nb];
    let mut blk_succs: Vec<Vec<BlockId>> = vec![Vec::new(); nb];

    for (bi, bb) in func.blocks.iter().enumerate() {
        for &p in &bb.params {
            blk_defs[bi].insert(p);
        }
        for inst in &bb.insts {
            let (def, pre_uses, post_uses, _) = inst_defs_uses(inst, &func.vreg_types);
            for u in pre_uses.into_iter().chain(post_uses) {
                if !blk_defs[bi].contains(u) {
                    blk_uses[bi].insert(u);
                }
            }
            if let Some(d) = def {
                blk_defs[bi].insert(d);
            }
        }
        let (tuses, tpost, succs, _) = term_uses_succs(&bb.term, cfg.direct_tail_arg_limit);
        for u in tuses.into_iter().chain(tpost) {
            if !blk_defs[bi].contains(u) {
                blk_uses[bi].insert(u);
            }
        }
        blk_succs[bi] = succs;
    }

    let (live_in, live_out) =
        mimoid_ir::mssa::compute_liveness_bitsets(n, &blk_uses, &blk_defs, &blk_succs);

    let mut pos = 0usize;
    let mut blk_start = vec![0usize; nb];
    let mut blk_end = vec![0usize; nb];
    let mut start = vec![usize::MAX; n];
    let mut end = vec![0usize; n];
    let mut call_positions = Vec::new();

    for &p in &func.params {
        if p < n {
            start[p] = 0;
            end[p] = end[p].max(1);
        }
    }
    pos += 2;

    for (bi, bb) in func.blocks.iter().enumerate() {
        blk_start[bi] = pos;
        for &p in &bb.params {
            if p < n {
                start[p] = start[p].min(pos);
                end[p] = end[p].max(pos + 1);
            }
        }
        pos += 1;
        for inst in &bb.insts {
            pos += 1;
            let (def, pre_uses, post_uses, is_call) = inst_defs_uses(inst, &func.vreg_types);
            for u in pre_uses {
                if u < n {
                    start[u] = start[u].min(pos);
                    end[u] = end[u].max(pos);
                }
            }
            pos += 1;
            if is_call {
                call_positions.push(pos);
            }
            pos += 1;
            for u in post_uses {
                if u < n {
                    start[u] = start[u].min(pos);
                    end[u] = end[u].max(pos);
                }
            }
            if let Some(d) = def
                && d < n
            {
                start[d] = start[d].min(pos);
                end[d] = end[d].max(pos);
            }
        }
        pos += 1;
        let (tuses, tpost, _, is_call) = term_uses_succs(&bb.term, cfg.direct_tail_arg_limit);
        for u in tuses {
            if u < n {
                start[u] = start[u].min(pos);
                end[u] = end[u].max(pos);
            }
        }
        pos += 1;
        if is_call {
            call_positions.push(pos);
        }
        pos += 1;
        for u in tpost {
            if u < n {
                start[u] = start[u].min(pos);
                end[u] = end[u].max(pos);
            }
        }
        blk_end[bi] = pos;
    }

    for bi in 0..nb {
        for v in live_in[bi].iter() {
            if v < n {
                start[v] = start[v].min(blk_start[bi]);
                end[v] = end[v].max(blk_start[bi]);
            }
        }
        for v in live_out[bi].iter() {
            if v < n {
                start[v] = start[v].min(blk_end[bi]);
                end[v] = end[v].max(blk_end[bi]);
            }
        }
    }

    for v in 0..n {
        if start[v] == usize::MAX {
            start[v] = 0;
            end[v] = 0;
        }
    }
    let vreg_intervals: Vec<(usize, usize)> = (0..n).map(|v| (start[v], end[v])).collect();

    let mut intervals: Vec<(usize, usize, VReg, bool)> = Vec::with_capacity(n);
    for v in 0..n {
        if skip_vregs.get(v).copied() == Some(true) {
            continue;
        }
        let crosses_call = call_positions
            .iter()
            .any(|&cp| start[v] < cp && cp < end[v]);
        intervals.push((start[v], end[v], v, crosses_call));
    }
    intervals.sort_by_key(|&(s, e, v, _)| (s, e, v));

    let mut active_caller: Vec<(usize, VReg, u8)> = Vec::new();
    let mut active_callee: Vec<(usize, VReg, u8)> = Vec::new();
    let mut free_caller: Vec<u8> = cfg.caller_saved.iter().copied().rev().collect();
    let mut free_callee: Vec<u8> = cfg.callee_saved.iter().copied().rev().collect();
    let mut used_callee_set = BTreeSet::new();
    let mut reg_of: Vec<Option<u8>> = vec![None; n];
    let mut spill_idx: Vec<Option<usize>> = vec![None; n];
    let mut next_spill = 0usize;

    for (s, e, v, crosses_call) in intervals {
        active_caller.retain(|&(ae, _, r)| {
            if ae <= s {
                free_caller.push(r);
                false
            } else {
                true
            }
        });
        active_callee.retain(|&(ae, _, r)| {
            if ae <= s {
                free_callee.push(r);
                false
            } else {
                true
            }
        });

        let spill_from = |active: &mut Vec<(usize, VReg, u8)>,
                          reg_of: &mut [Option<u8>],
                          spill_idx: &mut [Option<usize>],
                          next_spill: &mut usize|
         -> Option<u8> {
            let pos_max = active
                .iter()
                .enumerate()
                .max_by_key(|(_, x)| x.0)
                .map(|(idx, _)| idx)?;
            if active[pos_max].0 > e {
                let (_, victim, vr) = active.swap_remove(pos_max);
                reg_of[victim] = None;
                spill_idx[victim] = Some(*next_spill);
                *next_spill += 1;
                active.push((e, v, vr));
                Some(vr)
            } else {
                None
            }
        };

        let assigned = if !crosses_call && let Some(r) = free_caller.pop() {
            active_caller.push((e, v, r));
            Some(r)
        } else if let Some(r) = free_callee.pop() {
            active_callee.push((e, v, r));
            used_callee_set.insert(r);
            Some(r)
        } else if !crosses_call && !cfg.caller_saved.is_empty() {
            spill_from(
                &mut active_caller,
                &mut reg_of,
                &mut spill_idx,
                &mut next_spill,
            )
        } else {
            spill_from(
                &mut active_callee,
                &mut reg_of,
                &mut spill_idx,
                &mut next_spill,
            )
        };

        if let Some(r) = assigned {
            reg_of[v] = Some(r);
        } else {
            spill_idx[v] = Some(next_spill);
            next_spill += 1;
        }
    }

    let locs = (0..n)
        .map(|v| {
            if skip_vregs.get(v).copied() == Some(true) {
                RegLoc::Reg(0)
            } else if let Some(r) = reg_of[v] {
                RegLoc::Reg(r)
            } else {
                RegLoc::Stack(spill_idx[v].unwrap())
            }
        })
        .collect();

    RegAllocPlan {
        locs,
        used_callee: used_callee_set.into_iter().collect(),
        spill_count: next_spill,
        intervals: vreg_intervals,
    }
}

/// Packs non-overlapping `AllocCon { is_local: true }` stack regions using `plan.intervals`
/// extended across `Copy`/`Force`/`Select`/reuse/block-param aliases, interior field uses, and the
/// constructors, closures, and thunks that hold the region (ADR 0174 I1).
/// Returns `(relative_byte_offset_by_vreg, total_local_bytes)`.
pub(crate) fn pack_local_alloc_slots(
    func: &SsaFunc,
    plan: &RegAllocPlan,
) -> (BTreeMap<VReg, usize>, usize) {
    let n = func.num_vregs;
    let mut eff = plan.intervals.clone();
    if eff.len() < n {
        eff.resize(n, (0, 0));
    }
    let extend_end = |eff: &mut Vec<(usize, usize)>, target: VReg, new_end: usize| -> bool {
        if target < eff.len() && new_end > eff[target].1 {
            eff[target].1 = new_end;
            true
        } else {
            false
        }
    };

    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                // The new constructor is in the memory of the old one.
                if let SsaInst::AllocReuse {
                    dst, token: src, ..
                }
                | SsaInst::DropReuse {
                    dst_token: dst,
                    src,
                    ..
                } = inst
                {
                    let dst_end = eff.get(*dst).map_or(0, |iv| iv.1);
                    changed |= extend_end(&mut eff, *src, dst_end);
                }
                match inst {
                    SsaInst::Copy { dst, src } | SsaInst::Force { dst, src } => {
                        let dst_end = eff.get(*dst).map_or(0, |iv| iv.1);
                        changed |= extend_end(&mut eff, *src, dst_end);
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } => {
                        let dst_end = eff.get(*dst).map_or(0, |iv| iv.1);
                        changed |= extend_end(&mut eff, *then_val, dst_end);
                        changed |= extend_end(&mut eff, *else_val, dst_end);
                    }
                    // A value on the heap can refer to a local constructor too: the escape
                    // analysis keeps both in the function, but only one of them on the stack.
                    SsaInst::AllocCon { dst, fields, .. }
                    | SsaInst::AllocReuse { dst, fields, .. }
                    | SsaInst::MakeClosure {
                        dst,
                        captures: fields,
                        ..
                    }
                    | SsaInst::MakeBounceClosure {
                        dst,
                        captures: fields,
                        ..
                    }
                    | SsaInst::AllocThunk {
                        dst,
                        captures: fields,
                        ..
                    } => {
                        let dst_end = eff.get(*dst).map_or(0, |iv| iv.1);
                        for &f in fields {
                            changed |= extend_end(&mut eff, f, dst_end);
                        }
                    }
                    SsaInst::LoadField { dst, src, .. }
                        if func
                            .vreg_types
                            .get(*dst)
                            .copied()
                            .is_none_or(ValType::may_be_heap_ptr) =>
                    {
                        let dst_end = eff.get(*dst).map_or(0, |iv| iv.1);
                        changed |= extend_end(&mut eff, *src, dst_end);
                    }
                    _ => {}
                }
            }
            match &bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(tb) = func.blocks.get(*target) {
                        for (pi, &arg) in args.iter().enumerate() {
                            if let Some(&param) = tb.params.get(pi) {
                                let p_end = eff.get(param).map_or(0, |iv| iv.1);
                                changed |= extend_end(&mut eff, arg, p_end);
                            }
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
                    for (target, args) in [(then_target, then_args), (else_target, else_args)] {
                        if let Some(tb) = func.blocks.get(*target) {
                            for (pi, &arg) in args.iter().enumerate() {
                                if let Some(&param) = tb.params.get(pi) {
                                    let p_end = eff.get(param).map_or(0, |iv| iv.1);
                                    changed |= extend_end(&mut eff, arg, p_end);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut local_allocs: Vec<(usize, usize, VReg, usize)> = Vec::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::AllocCon {
                dst,
                fields,
                is_local: true,
                ..
            } = inst
            {
                let sz = 16 + fields.len() * 8;
                let (s, e) = eff.get(*dst).copied().unwrap_or((0, 0));
                local_allocs.push((s, e.max(s), *dst, sz));
            }
        }
    }
    local_allocs.sort_by_key(|&(s, e, dst, _)| (s, e, dst));

    // (offset_bytes, capacity_bytes, busy_until)
    let mut slots: Vec<(usize, usize, usize)> = Vec::new();
    let mut offsets = BTreeMap::new();
    let mut total_bytes = 0usize;

    for (s, e, dst, sz) in local_allocs {
        let best = slots
            .iter()
            .enumerate()
            .filter(|(_, (_, cap, busy_until))| *cap >= sz && *busy_until < s)
            .min_by_key(|(_, (off, cap, _))| (*cap, *off))
            .map(|(idx, _)| idx);

        let off = if let Some(idx) = best {
            slots[idx].2 = slots[idx].2.max(e);
            slots[idx].0
        } else {
            let off = total_bytes;
            total_bytes += sz;
            slots.push((off, sz, e));
            off
        };
        offsets.insert(dst, off);
    }

    (offsets, total_bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyOp {
    SaveToTemp { src: RegLoc, tmp_idx: usize },
    RegMove { dst: u8, src: u8 },
    LoadStack { dst: u8, slot: usize },
    StoreTempToStack { slot: usize, tmp_idx: usize },
}

/// Resolves simultaneous `(dst, src)` transfers (with pairwise distinct `dst`) without clobbering
/// sources, breaking register cycles with `scratch_reg` and staging stack-to-stack moves via `tmp_idx`.
pub(crate) fn plan_parallel_copies(pairs: &[(RegLoc, RegLoc)], scratch_reg: u8) -> Vec<CopyOp> {
    let mut reg_moves: Vec<(u8, u8)> = Vec::new();
    let mut s2r: Vec<(u8, usize)> = Vec::new();
    let mut s2s: Vec<(usize, RegLoc)> = Vec::new();

    for &(dst, src) in pairs {
        if dst == src {
            continue;
        }
        match dst {
            RegLoc::Reg(dr) => match src {
                RegLoc::Reg(sr) => reg_moves.push((dr, sr)),
                RegLoc::Stack(so) => s2r.push((dr, so)),
            },
            RegLoc::Stack(doff) => s2s.push((doff, src)),
        }
    }

    let mut ops = Vec::with_capacity(pairs.len() * 2);
    for (i, &(_, src)) in s2s.iter().enumerate() {
        ops.push(CopyOp::SaveToTemp { src, tmp_idx: i });
    }

    while !reg_moves.is_empty() {
        if let Some(idx) = (0..reg_moves.len())
            .find(|&idx| !reg_moves.iter().any(|&(_, sr)| sr == reg_moves[idx].0))
        {
            let (dr, sr) = reg_moves.swap_remove(idx);
            ops.push(CopyOp::RegMove { dst: dr, src: sr });
        } else {
            let (dr, sr) = reg_moves.pop().unwrap();
            ops.push(CopyOp::RegMove {
                dst: scratch_reg,
                src: sr,
            });
            let mut cur = sr;
            while cur != dr {
                let pos = reg_moves
                    .iter()
                    .position(|&(d, _)| d == cur)
                    .expect("parallel copy cycle must close");
                let (d, s) = reg_moves.swap_remove(pos);
                ops.push(CopyOp::RegMove { dst: d, src: s });
                cur = s;
            }
            ops.push(CopyOp::RegMove {
                dst: dr,
                src: scratch_reg,
            });
        }
    }

    for (dr, so) in s2r {
        ops.push(CopyOp::LoadStack { dst: dr, slot: so });
    }
    for (i, (doff, _)) in s2s.into_iter().enumerate() {
        ops.push(CopyOp::StoreTempToStack {
            slot: doff,
            tmp_idx: i,
        });
    }
    ops
}

pub(crate) const TAG_STRING: u32 = 0x5354_5200; // "STR\0"
pub(crate) const TAG_CLOSURE: u32 = 0x434C_4F53; // "CLOS"
const _: () = assert!(
    TAG_STRING == mimoid_ir::cycle_rt::TAG_STRING
        && TAG_CLOSURE == mimoid_ir::cycle_rt::TAG_CLOSURE
);
/// State that `__mimoid_reset_heap` clears (ADR 0209).
pub(crate) const CYCLE_RESET_WORDS: [CycleWord; 4] = [
    CycleWord::ListLen,
    CycleWord::Made,
    CycleWord::MadeLimitExtra,
    CycleWord::UsedLimitExtra,
];
/// Internal names of the cycle collection (ADR 0209).
pub(crate) const CYCLE_NEW_SYM: &str = "__mimoid_cyc_new";
pub(crate) const CYCLE_UNLINK_SYM: &str = "__mimoid_cyc_unlink";
pub(crate) const CYCLE_COLLECT_SYM: &str = "__mimoid_collect_cycles";
/// Returns the address of the state, in outputs that check themselves.
pub(crate) const CYCLE_STATE_SYM: &str = "__mimoid_test_cycle_state";

/// Counts total, load/store, and branch instructions in an AArch64 4-byte fixed-width `.text` section.
#[must_use]
pub fn measure_aarch64_text_metrics(text: &[u8]) -> NativeCodeMetrics {
    let mut metrics = NativeCodeMetrics::default();
    for &chunk in text.as_chunks::<4>().0 {
        let insn = u32::from_le_bytes(chunk);
        metrics.total_insns += 1;
        if is_aarch64_mem_insn(insn) {
            metrics.mem_insns += 1;
        } else if is_aarch64_branch_insn(insn) {
            metrics.branch_insns += 1;
        }
    }
    metrics
}

fn is_aarch64_mem_insn(insn: u32) -> bool {
    // A64 Loads and Stores occupy op0 bits [27:25] == x1x0 (bit 27 set, bit 25 clear).
    (insn & 0x0A00_0000) == 0x0800_0000
}

fn is_aarch64_branch_insn(insn: u32) -> bool {
    // B / BL (unconditional immediate)
    (insn & 0x7C00_0000) == 0x1400_0000
        // B.cond (conditional immediate)
        || (insn & 0xFE00_0000) == 0x5400_0000
        // CBZ / CBNZ (compare and branch)
        || (insn & 0x7E00_0000) == 0x3400_0000
        // TBZ / TBNZ (test and branch)
        || (insn & 0x7E00_0000) == 0x3600_0000
        // BR / BLR / RET (unconditional register)
        || (insn & 0xFE00_0000) == 0xD600_0000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeOsKind {
    Darwin,
    LinuxGnu,
    LinuxMusl,
    WindowsGnu,
    WindowsMsvc,
}

impl NativeOsKind {
    /// Returns `true` if this OS kind targets Windows (GNU or MSVC).
    #[must_use]
    pub const fn is_windows(self) -> bool {
        matches!(self, Self::WindowsGnu | Self::WindowsMsvc)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelocKind {
    Aarch64Call26,
    Aarch64Jump26,
    Aarch64AdrpAddPage21,
    Aarch64AdrpLdrPage21,
    X86CallRel32,
    X86JmpRel32,
    X86LeaRipRel32,
    X86CmpRipRel32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelocTarget {
    Rodata(usize),
    Data(usize),
    Func(String),
}

#[derive(Debug, Clone)]
pub struct NativeReloc {
    pub offset: usize,
    pub kind: RelocKind,
    pub target: RelocTarget,
}

#[derive(Debug, Clone)]
pub struct NativeSymbol {
    pub name: String,
    pub offset: usize,
    pub is_global: bool,
}

#[derive(Debug, Clone)]
pub struct NativeObject {
    pub text: Vec<u8>,
    pub rodata: Vec<u8>,
    pub data_size: usize,
    pub symbols: Vec<NativeSymbol>,
    pub relocs: Vec<NativeReloc>,
    pub extern_imports: Vec<String>,
    pub entry_offset: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) struct NativeFuncMeta {
    pub arity: usize,
    pub adapter_idx: Option<usize>,
    pub bounce_adapter_idx: Option<usize>,
    pub step_adapter_idx: Option<usize>,
}

/// Suffix of the internal symbol that keeps the body of a wrapped exported function (ADR 0182).
pub(crate) const RUN_STACK_BODY_SUFFIX: &str = "__mimoid_rs_body";
/// Local switching function the executable entry calls the user's entry function through
/// (ADR 0182).
pub(crate) const RUN_STACK_ENTRY_SYM: &str = "__mimoid_run_stack_entry";
/// libc functions a multithreaded library imports for its per-thread run stack (ADR 0182).
pub(crate) const RUN_STACK_MT_IMPORTS: [&str; 5] = [
    "pthread_key_create",
    "pthread_getspecific",
    "pthread_setspecific",
    "calloc",
    "free",
];

/// Where a native output switches to the reserved run stack (ADR 0182).
pub(crate) struct RunStackPlan {
    /// Reserved bytes; `0` means the output does not switch.
    pub(crate) bytes: u64,
    /// A library output (`StaticLib`, `SharedLib`, `Obj`) on a target that switches; it
    /// exports `__mimoid_release_run_stack`.
    pub(crate) lib: bool,
    /// The state is per thread (POSIX thread-specific data) rather than in the data section.
    pub(crate) mt: bool,
    /// The exported functions of a `StaticLib` or `SharedLib` that may throw report an
    /// exception that leaves them, at the outermost call (ADR 0193).
    pub(crate) exc_exit: bool,
    /// The call depth of `exc_exit` is updated atomically (multithreaded output).
    pub(crate) atomic_depth: bool,
    /// The exported functions of a single-threaded `StaticLib` or `SharedLib` record the
    /// thread inside and stop a second thread that enters at the same time (ADR 0194).
    pub(crate) owner_guard: bool,
    wrapped: BTreeSet<String>,
}

impl RunStackPlan {
    pub(crate) fn new(program: &SsaProgram, opts: &CompileOptions, emit_entry: bool) -> Self {
        let switching_target = matches!(
            opts.target,
            TargetTriple::Aarch64AppleDarwin
                | TargetTriple::Aarch64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxMusl
        );
        let bytes = opts.effective_run_stack_bytes();
        let lib = switching_target && !emit_entry;
        let mt = lib && opts.concurrency == ConcurrencyMode::MultiThread;
        let exc_exit = !emit_entry && opts.emit.is_library() && program_has_exceptions(program);
        let owner_guard = !emit_entry
            && opts.emit.is_library()
            && opts.concurrency == ConcurrencyMode::SingleThread;
        let wrapped = if (bytes != 0 && lib) || exc_exit || owner_guard {
            program
                .funcs
                .iter()
                .filter(|f| f.is_pub || f.name == "main")
                .map(|f| f.name.clone())
                .collect()
        } else {
            BTreeSet::new()
        };
        Self {
            bytes,
            lib,
            mt,
            exc_exit,
            atomic_depth: opts.concurrency == ConcurrencyMode::MultiThread,
            owner_guard,
            wrapped,
        }
    }

    /// Whether the exported function `name` gets a wrapper: a switching function (ADR 0182),
    /// the exit check of ADR 0193, or the call owner guard of ADR 0194.
    pub(crate) fn wraps(&self, name: &str) -> bool {
        self.wrapped.contains(name)
    }

    /// Whether the wrappers switch to the reserved stack (ADR 0182).
    pub(crate) fn switches(&self) -> bool {
        self.bytes != 0 && self.lib
    }
}

pub(crate) struct NativeFuncLookup<'a> {
    syms: RefSymTable<'a>,
    meta: Vec<NativeFuncMeta>,
    pub adapter_funcs: Vec<&'a SsaFunc>,
    pub bounce_adapter_funcs: Vec<&'a SsaFunc>,
}

impl<'a> NativeFuncLookup<'a> {
    pub fn from_program(program: &'a SsaProgram) -> Self {
        let mut closure_target_names: BTreeSet<&str> = BTreeSet::new();
        let mut bounce_target_names: BTreeSet<&str> = BTreeSet::new();
        for f in &program.funcs {
            for bb in &f.blocks {
                for inst in &bb.insts {
                    match inst {
                        SsaInst::MakeClosure { func, .. } => {
                            closure_target_names.insert(func.as_str());
                        }
                        SsaInst::MakeBounceClosure { func, .. } => {
                            bounce_target_names.insert(func.as_str());
                        }
                        _ => {}
                    }
                }
            }
        }
        // Transitively include step_func targets for escaping closures.
        let mut changed = true;
        while changed {
            changed = false;
            for f in &program.funcs {
                if closure_target_names.contains(f.name.as_str())
                    && let Some(sf) = f.step_func.as_deref()
                    && closure_target_names.insert(sf)
                {
                    changed = true;
                }
            }
        }
        let mut syms = RefSymTable::with_capacity(program.funcs.len());
        let mut meta = Vec::with_capacity(program.funcs.len());
        let mut adapter_funcs: Vec<&'a SsaFunc> = Vec::new();
        let mut bounce_adapter_funcs: Vec<&'a SsaFunc> = Vec::new();
        for f in &program.funcs {
            let adapter_idx =
                if !f.params.is_empty() && closure_target_names.contains(f.name.as_str()) {
                    let id = adapter_funcs.len();
                    adapter_funcs.push(f);
                    Some(id)
                } else {
                    None
                };
            let bounce_adapter_idx = if bounce_target_names.contains(f.name.as_str()) {
                let id = bounce_adapter_funcs.len();
                bounce_adapter_funcs.push(f);
                Some(id)
            } else {
                None
            };
            let sym_id = syms.intern(&f.name);
            let entry = NativeFuncMeta {
                arity: f.params.len(),
                adapter_idx,
                bounce_adapter_idx,
                step_adapter_idx: None,
            };
            let idx = sym_id.as_usize();
            if idx < meta.len() {
                meta[idx] = entry;
            } else {
                meta.push(entry);
            }
        }
        for f in &program.funcs {
            let sid = if f.returns_bounce {
                syms.get(&f.name)
                    .and_then(|id| meta[id.as_usize()].adapter_idx)
            } else if let Some(sf) = &f.step_func {
                syms.get(sf).and_then(|id| meta[id.as_usize()].adapter_idx)
            } else {
                None
            };
            if let Some(id) = syms.get(&f.name) {
                meta[id.as_usize()].step_adapter_idx = sid;
            }
        }
        Self {
            syms,
            meta,
            adapter_funcs,
            bounce_adapter_funcs,
        }
    }

    #[inline]
    pub fn get(&self, name: &str) -> Option<NativeFuncMeta> {
        self.syms.get(name).map(|id| self.meta[id.as_usize()])
    }

    #[inline]
    pub fn contains(&self, name: &str) -> bool {
        self.syms.get(name).is_some()
    }
}

pub struct RodataPool {
    pub bytes: Vec<u8>,
    pub offsets: SymMap<usize>,
    pub bigint_offsets: BTreeMap<(bool, Vec<u64>), usize>,
    pub closure_data_offsets: SymMap<usize>,
    /// Runtime-error reporting tables (ADR 0161, ADR 0162).
    pub cyclic: CyclicReportTables,
    /// `(kind, rodata offset, byte length)` of each runtime-failure message, present only when
    /// the program can report one (root ADR 0163, 0170).
    pub runtime_fail_msgs: Vec<(RuntimeFailure, usize, usize)>,
    /// Data offset of the state of the cycle collection, when the program makes candidates
    /// (ADR 0209).
    pub cycle_state: Option<usize>,
    /// Data offset and size of the cell that every trampoline shares (ADR 0264).
    pub bounce_slot: Option<(usize, usize)>,
    /// Data offset of the function that waits for a thunk that another thread evaluates, when
    /// the program makes threads (ADR 0216).
    pub thunk_wait: Option<usize>,
    /// Data offset of the four opt-in safepoint thread-state words (`MASK`, `HOLD`, `THREAD`,
    /// `EXC_ASYNC`) followed by the shared non-swapped request mark word (root ADR 0250, 0459).
    pub safepoint_state: Option<usize>,
    /// Data offset of the `rt_safepoint` function pointer, allocated only when `safepoints` is
    /// enabled and the program contains at least one `SsaInst::Safepoint` (root ADR 0250).
    pub safepoint_fn: Option<usize>,
}

/// Rodata and data-section layout used to report cyclic thunks (ADR 0161) and to place CAF
/// cells (ADR 0162).
#[derive(Debug, Clone, Default)]
pub struct CyclicReportTables {
    /// `(rodata offset, byte length)` of `origins[i].cyclic_message`.
    pub origin_msgs: Vec<(usize, usize)>,
    /// `(rodata offset, byte length)` of [`DEFAULT_CYCLIC_MESSAGE`].
    pub default_msg: (usize, usize),
    /// Thunk functions emitted in this object and the origin reported when their cell cycles.
    pub thunk_origins: Vec<(String, u32)>,
    /// CAF cells: CAF function name, data offset of the 32-byte cell, and reported origin.
    pub caf_cells: Vec<NativeCafCell>,
}

#[derive(Debug, Clone)]
pub struct NativeCafCell {
    pub func: String,
    pub data_off: usize,
    pub origin: Option<u32>,
}

/// The host effect that starts a thread (ADR 0216). Only a module that has it gets the functions
/// for threads.
const THREAD_FORK_EFFECT: &str = "rt_thread_fork";

/// The words of the data section that every thread of a single-threaded library has for itself, in
/// the order in which `__mimoid_swap_thread_state` keeps them (ADR 0216). The words of ADR 0193
/// and ADR 0194 are among them, because each thread is inside the library on its own.
pub(crate) const THREAD_STATE_WORDS: [usize; 11] = [
    DATA_OFF_DEPTH,
    DATA_OFF_EXC_ACTIVE,
    DATA_OFF_EXC_VAL,
    DATA_OFF_FORCE_YIELD_CHILD,
    DATA_OFF_FORCE_YIELD_CONT,
    DATA_OFF_FORCE_CONT_HEAD,
    DATA_OFF_FORCE_CONT_LEN,
    DATA_OFF_RUN_STACK_BASE,
    DATA_OFF_RUN_STACK_NEST,
    DATA_OFF_LIB_CALL_DEPTH,
    DATA_OFF_CALL_OWNER,
];

/// Extra per-thread words appended after `THREAD_STATE_WORDS` when `safepoints` is enabled
/// (root ADR 0250, 0459): `MASK`, `HOLD`, `THREAD`, `EXC_ASYNC`, followed by the shared
/// non-swapped request mark word.
pub(crate) const SAFEPOINT_EXTRA_WORDS: usize = 4;
pub(crate) const SAFEPOINT_MASK_OFF: usize = 0;
pub(crate) const SAFEPOINT_HOLD_OFF: usize = 8;
pub(crate) const SAFEPOINT_THREAD_OFF: usize = 16;
pub(crate) const SAFEPOINT_EXC_ASYNC_OFF: usize = 24;
#[allow(dead_code)] // Read by safepoint fast-path lowering (root ADR 0250) and tests (0459).
pub(crate) const SAFEPOINT_REQUEST_OFF: usize = 32;
pub(crate) const SAFEPOINT_STATE_BYTES: usize = 5 * 8;
pub(crate) const SWAP_THREAD_STATE_SYM: &str = "__mimoid_swap_thread_state";
pub(crate) const SWAP_THREAD_STATE_SAFEPOINTS_SYM: &str = "__mimoid_swap_thread_state_15";

pub(crate) fn thread_state_words(safepoint_state: Option<usize>) -> Vec<usize> {
    let mut words = THREAD_STATE_WORDS.to_vec();
    if let Some(base) = safepoint_state {
        words.extend([
            base + SAFEPOINT_MASK_OFF,
            base + SAFEPOINT_HOLD_OFF,
            base + SAFEPOINT_THREAD_OFF,
            base + SAFEPOINT_EXC_ASYNC_OFF,
        ]);
    }
    words
}

pub(crate) fn swap_thread_state_sym(safepoint_state: Option<usize>) -> &'static str {
    if safepoint_state.is_some() {
        SWAP_THREAD_STATE_SAFEPOINTS_SYM
    } else {
        SWAP_THREAD_STATE_SYM
    }
}

const _: () = assert!(SAFEPOINT_EXTRA_WORDS == 4);
const _: () = assert!(SAFEPOINT_REQUEST_OFF == SAFEPOINT_EXC_ASYNC_OFF + 8);
const _: () = assert!(SAFEPOINT_STATE_BYTES == SAFEPOINT_REQUEST_OFF + 8);
const _: () = assert!(SAFEPOINT_STATE_BYTES == (SAFEPOINT_EXTRA_WORDS + 1) * 8);

/// The value of `DATA_OFF_DEPTH` before the first call.
pub(crate) fn initial_depth(opts: &CompileOptions) -> u64 {
    match opts.limits.default_depth_limit {
        0 => i64::MAX as u64,
        limit => u64::from(limit),
    }
}

impl RodataPool {
    /// Size of the zero-initialized data section: runtime words, static closures, CAF cells, the
    /// state of the cycle collection and the cell of the trampolines.
    #[must_use]
    pub fn data_size(&self) -> usize {
        NATIVE_DATA_SIZE
            + self.closure_data_offsets.len() * 32
            + self.cyclic.caf_cells.len() * CAF_CELL_BYTES
            + self.cycle_state.map_or(0, |_| CYCLE_STATE_BYTES)
            + self.bounce_slot.map_or(0, |(_, size)| size)
            + self.thunk_wait.map_or(0, |_| 8)
            + self.safepoint_state.map_or(0, |_| SAFEPOINT_STATE_BYTES)
            + self.safepoint_fn.map_or(0, |_| 8)
    }
}

impl RodataPool {
    /// Appends a message padded to 8 bytes and returns its `(offset, byte length)`.
    pub(crate) fn push_message(&mut self, text: &str) -> (usize, usize) {
        push_rodata_bytes(&mut self.bytes, text.as_bytes())
    }
}

pub(crate) const DATA_OFF_HEAP_BASE: usize = 0;
pub(crate) const DATA_OFF_HEAP_CUR: usize = 8;
pub(crate) const DATA_OFF_HEAP_END: usize = 16;
pub(crate) const DATA_OFF_INITED: usize = 24;
pub(crate) const DATA_OFF_FUEL: usize = 32;
pub(crate) const DATA_OFF_DEPTH: usize = 40;
pub(crate) const DATA_OFF_HEAP_USED: usize = 48;
pub(crate) const DATA_OFF_HEAP_LIMIT: usize = 56;
pub(crate) const DATA_OFF_ERR: usize = 64;
pub(crate) const DATA_OFF_HOST_CTX: usize = 72;
pub(crate) const DATA_OFF_HOST_FN: usize = 80;
pub(crate) const DATA_OFF_HEAP_MIN: usize = 88;
pub(crate) const DATA_OFF_HEAP_MAX: usize = 96;
pub(crate) const DATA_OFF_EXC_ACTIVE: usize = 104;
pub(crate) const DATA_OFF_EXC_VAL: usize = 112;
pub(crate) const DATA_OFF_ARENA_HEAD: usize = 120; // intrusive singly-linked list of 16 MiB bump arenas
pub(crate) const DATA_OFF_FREELIST_BINS: usize = 128; // u64 x 8 bins: [16, 24, 32, 48, 64, 96, 128, 256]
pub(crate) const DATA_OFF_HEAP_LOCK: usize = 192; // u32 spinlock for is_mt freelist/arena sync
pub(crate) const DATA_OFF_FORCE_YIELD_CHILD: usize = 200; // !is_mt ThunkYield child thunk/value (root ADR 0160)
pub(crate) const DATA_OFF_FORCE_YIELD_CONT: usize = 208; // !is_mt ThunkYield cont_fn ptr (0 = none)
pub(crate) const DATA_OFF_FORCE_CONT_HEAD: usize = 216; // !is_mt ForceContChunk list head (0 = none)
pub(crate) const DATA_OFF_FORCE_CONT_LEN: usize = 224; // !is_mt live ForceContFrame count
/// Origin of the last runtime error plus one; `0` means none (ADR 0161).
pub(crate) const DATA_OFF_ERR_ORIGIN: usize = 232;
/// Base of the reserved run stack of the single-threaded runtime and of executables;
/// `0` while none is reserved (ADR 0182).
pub(crate) const DATA_OFF_RUN_STACK_BASE: usize = 240;
/// Switching functions running on the reserved stack (ADR 0182).
pub(crate) const DATA_OFF_RUN_STACK_NEST: usize = 248;
/// `pthread_key_t` of the per-thread run stack state of multithreaded libraries (ADR 0182).
pub(crate) const DATA_OFF_RUN_STACK_KEY: usize = 256;
/// Key state (`u32`): `0` none, `1` being created, `2` ready, `3` failed (ADR 0182).
pub(crate) const DATA_OFF_RUN_STACK_KEY_STATE: usize = 264;
/// Nesting depth of calls to the exported functions of a library (ADR 0193).
pub(crate) const DATA_OFF_LIB_CALL_DEPTH: usize = 272;
/// Thread that is inside the library; `0` when no thread is (single-threaded libraries only,
/// ADR 0194).
pub(crate) const DATA_OFF_CALL_OWNER: usize = 280;
/// `u64` x 32: the spans of each size class that have a free block (ADR 0222).
pub(crate) const DATA_OFF_SPAN_HEADS: usize = 288;
/// `u64` x 2: empty spans that any class of the same span size may take, small and large.
pub(crate) const DATA_OFF_SPAN_CACHE: usize = 544;
/// `u64` x 2: how many spans each cache holds.
pub(crate) const DATA_OFF_SPAN_COUNT: usize = 560;
/// Every span, for `__mimoid_reset_heap`.
pub(crate) const DATA_OFF_SPAN_ALL: usize = 576;
/// Blocks above `SPAN_MAX_BLOCK`, for `__mimoid_reset_heap`.
pub(crate) const DATA_OFF_BIG_HEAD: usize = 584;
/// One empty continuation chunk kept for the next push, or 0.
pub(crate) const DATA_OFF_FORCE_CONT_SPARE: usize = 592;
/// Executables: nonzero once the first arena is used up (ADR 0239).
pub(crate) const DATA_OFF_EXE_LATE: usize = 600;
/// Executables: start of the first arena, or `0` when there is none (ADR 0239).
pub(crate) const DATA_OFF_EXE_FIRST: usize = 608;
/// Executables: free lists of blocks up to 256 bytes. The list of `n` bytes is at `n` (ADR 0239).
pub(crate) const DATA_OFF_EXE_BINS: usize = 616;
pub(crate) const NATIVE_DATA_SIZE: usize = DATA_OFF_EXE_BINS + 264;
pub(crate) const NATIVE_ALLOC_COOKIE_SPAN: u64 = 0x4D49_4D4F_5350_414E; // "MIMOSPAN"
/// Largest block of a span. A larger one gets a mapping of its own.
pub(crate) const SPAN_MAX_BLOCK: u64 = 65536;
pub(crate) const SPAN_SMALL_BYTES: u64 = 64 * 1024; // classes up to 4096 bytes
pub(crate) const SPAN_LARGE_BYTES: u64 = 1024 * 1024;
pub(crate) const SPAN_CACHE_MAX: [u64; 2] = [64, 16]; // small and large spans
pub(crate) const SPAN_HDR: u32 = 96;
// Offsets in the header of a span.
pub(crate) const SP_NEXT: usize = 0;
pub(crate) const SP_PREV: usize = 8;
pub(crate) const SP_ALL_NEXT: usize = 16;
pub(crate) const SP_ALL_PREV: usize = 24;
pub(crate) const SP_FREE: usize = 32; // a free block holds the next one at payload + 8
pub(crate) const SP_LIVE: usize = 40;
pub(crate) const SP_BUMP: usize = 48;
pub(crate) const SP_END: usize = 56;
pub(crate) const SP_CLASS: usize = 64; // address of the list head of the class
pub(crate) const SP_BYTES: usize = 72;
pub(crate) const SP_DIRTY: usize = 80; // end of the part that has been handed out once
// The switching code reads `nest` at `base + 8`, as in the per-thread state.
const _: () = assert!(DATA_OFF_RUN_STACK_NEST == DATA_OFF_RUN_STACK_BASE + 8);
pub(crate) const NATIVE_ALLOC_COOKIE: u64 = 0x4D49_4D4F_4259_5445; // "MIMOBYTE"
pub(crate) const NATIVE_ALLOC_COOKIE_MMAP: u64 = 0x4D49_4D4F_4D4D_4150; // "MIMOMMAP"
pub(crate) const NATIVE_FREELIST_BIN_SIZES: [usize; 8] = [16, 24, 32, 48, 64, 96, 128, 256];
pub(crate) const NATIVE_ARENA_BYTES: u64 = 16 * 1024 * 1024;
/// Binary logarithm of the bytes that an executable allocates before it starts to reclaim values.
/// Tests build with `--cfg mimoid_small_first_arena` to reach the switch early (ADR 0239 A4).
pub(crate) const EXE_FIRST_ARENA_LOG2: u32 = if cfg!(mimoid_small_first_arena) {
    14
} else {
    24
};
/// Largest block of an executable that has the 8-byte header and its own free list (ADR 0239).
pub(crate) const EXE_SMALL_MAX: u32 = 256;

/// How the output gets and returns the memory of values (ADR 0239).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeapPlan {
    /// The allocator of libraries, which counts the bytes in use.
    Library,
    /// Windows executables never return memory.
    Never,
    /// Executables with thunks or mutable cells reclaim from the start.
    Reclaim,
    /// Other executables only bump until the first arena is used up, and reclaim after that.
    Switch,
}

impl HeapPlan {
    fn new(as_exe: bool, os: NativeOsKind, opts: &CompileOptions, updates_cells: bool) -> Self {
        if !as_exe {
            Self::Library
        } else if os.is_windows() {
            Self::Never
        } else if opts.limits.metering != MeteringMode::Disabled
            || opts.concurrency == ConcurrencyMode::MultiThread
        {
            Self::Library
        } else if updates_cells {
            Self::Reclaim
        } else {
            Self::Switch
        }
    }

    /// Blocks up to `EXE_SMALL_MAX` bytes have the 8-byte header.
    const fn has_short_headers(self) -> bool {
        matches!(self, Self::Reclaim | Self::Switch)
    }
}

pub(crate) const NATIVE_ERR_STEP_LIMIT: u64 = 1;
pub(crate) const NATIVE_ERR_DEPTH_LIMIT: u64 = 2;
pub(crate) const NATIVE_ERR_CYCLIC_THUNK: u64 = 3;
pub(crate) const NATIVE_ERR_HEAP_LIMIT: u64 = 4;
pub(crate) const NATIVE_ERR_HOST_EFFECT: u64 = 5;
pub(crate) const NATIVE_ERR_NUMERIC_OVERFLOW: u64 = 6;
pub(crate) const NATIVE_ERR_MATCH_FAIL: u64 = 7;
pub(crate) const NATIVE_ERR_ASSUME_FAIL: u64 = 8;
pub(crate) const NATIVE_ERR_UNCAUGHT_EXCEPTION: u64 = 9;
pub(crate) const NATIVE_ERR_DIVISION_BY_ZERO: u64 = 10;
pub(crate) const NATIVE_ERR_INTEGER_OUT_OF_RANGE: u64 = 11;
pub(crate) const NATIVE_ERR_FIXED_WIDTH_OVERFLOW: u64 = 12;
pub(crate) const NATIVE_ERR_INVALID_CHAR: u64 = 13;
pub(crate) const NATIVE_ERR_UNSUPPORTED: u64 = 14;

/// Native error value stored for a runtime failure (root ADR 0163, 0170, 0191, 0259).
pub(crate) const fn native_runtime_fail_code(kind: RuntimeFailure) -> u64 {
    match kind {
        RuntimeFailure::MatchFail => NATIVE_ERR_MATCH_FAIL,
        RuntimeFailure::AssumeFail => NATIVE_ERR_ASSUME_FAIL,
        RuntimeFailure::HeapLimit => NATIVE_ERR_HEAP_LIMIT,
        RuntimeFailure::NumericOverflow => NATIVE_ERR_NUMERIC_OVERFLOW,
        RuntimeFailure::DivisionByZero => NATIVE_ERR_DIVISION_BY_ZERO,
        RuntimeFailure::IntegerOutOfRange => NATIVE_ERR_INTEGER_OUT_OF_RANGE,
        RuntimeFailure::FixedWidthOverflow => NATIVE_ERR_FIXED_WIDTH_OVERFLOW,
        RuntimeFailure::InvalidChar => NATIVE_ERR_INVALID_CHAR,
        RuntimeFailure::Unsupported => NATIVE_ERR_UNSUPPORTED,
    }
}

/// Exit status of executables that stop on a reported runtime error (`EX_SOFTWARE`, ADR 0161).
pub const MIMOID_EXIT_RUNTIME_ERROR: i32 = 70;
/// Message written to fd 2 when a cyclic thunk has no origin (ADR 0161).
pub const DEFAULT_CYCLIC_MESSAGE: &str = "mimoid: runtime error 3: cyclic thunk\n";
/// Message written to fd 2 when an executable gets no memory for a value (ADR 0239).
pub(crate) const OUT_OF_MEMORY_MESSAGE: &str = "mimoid: runtime error 4: out of memory\n";
/// Message written to fd 2 when `main` returns with an uncaught exception (ADR 0167).
pub(crate) const UNCAUGHT_EXCEPTION_MESSAGE: &str = "mimoid: runtime error 9: uncaught exception\n";
/// Message written to fd 2 when a second thread enters a single-threaded library (ADR 0194).
pub(crate) const CONCURRENT_CALL_MESSAGE: &str =
    "mimoid: concurrent call into a single-threaded library\n";

pub(crate) fn host_opaque_type_id(tag: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in tag.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

pub(crate) fn collect_host_indices(
    program: &SsaProgram,
) -> BTreeMap<(Option<String>, String), usize> {
    let mut map = BTreeMap::new();
    for h in &program.host_effects {
        let key = (h.eff.clone(), h.op.clone());
        let next = map.len();
        map.entry(key).or_insert(next);
    }
    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::HostCall { eff, op, .. } = inst {
                    let key = (eff.clone(), op.clone());
                    let next = map.len();
                    map.entry(key).or_insert(next);
                }
            }
        }
    }
    map
}

/// Whether `func` looks at the error value itself, so that it can free its scratch boxes before
/// it returns (root ADR 0185).
pub(crate) fn checks_failures_itself(func: &SsaFunc) -> bool {
    func.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        matches!(
            i,
            SsaInst::UnOp {
                op: PrimOp::ExactFailed,
                ..
            }
        )
    })
}

pub(crate) fn program_has_exact_ops(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.ret_type == ValType::SmallInt
            || f.vreg_types.contains(&ValType::SmallInt)
            || f.blocks.iter().any(|b| {
                b.insts
                    .iter()
                    .any(|i| matches!(i, SsaInst::BigIntLit { .. }))
            })
    })
}

pub(crate) fn program_has_str_ext_prims(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::UnOp {
                        op: PrimOp::CharToStr | PrimOp::IntToStr,
                        ..
                    } | SsaInst::TriOp {
                        op: PrimOp::StrSlice,
                        ..
                    }
                )
            })
        })
    })
}

/// The list functions of the runtime that a program calls. The others are left out, because
/// nothing else refers to them.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ListHelpers {
    pub append: bool,
    pub length: bool,
    pub reverse: bool,
    pub range: bool,
}

impl ListHelpers {
    pub(crate) fn of(program: &SsaProgram) -> Self {
        let mut used = Self::default();
        for inst in program
            .funcs
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
        {
            match inst {
                SsaInst::BinOp {
                    op: PrimOp::Append, ..
                } => used.append = true,
                SsaInst::Builtin { name, .. } => match name.as_str() {
                    "List.length" | "List.isEmpty" => used.length = true,
                    "List.reverse" => used.reverse = true,
                    "List.range" => used.range = true,
                    _ => {}
                },
                _ => {}
            }
        }
        used
    }
}

pub(crate) fn small_int_imm_native(neg: bool, trimmed_words: &[u64]) -> Option<i64> {
    if trimmed_words.is_empty() {
        return Some(1);
    }
    if trimmed_words.len() == 1 {
        let w = trimmed_words[0];
        if !neg && w <= 0x3FFF_FFFF_FFFF_FFFF {
            return Some(((w as i64) << 1) | 1);
        }
        if neg && w <= 0x4000_0000_0000_0000 {
            let signed = if w == 0x4000_0000_0000_0000 {
                -(1i64 << 62)
            } else {
                -(w as i64)
            };
            return Some((signed << 1) | 1);
        }
    }
    None
}

impl RodataPool {
    pub(crate) fn collect(
        program: &SsaProgram,
        fn_lookup: &NativeFuncLookup<'_>,
        count_refs: bool,
        safepoints: bool,
    ) -> Self {
        let mut bytes = Vec::new();
        let mut offsets = SymMap::new();
        let mut bigint_offsets = BTreeMap::new();
        let mut closure_data_offsets = SymMap::new();
        for func in &program.funcs {
            let mut immortal_vregs = BitSet::with_bits(func.num_vregs);
            for bb in &func.blocks {
                for inst in &bb.insts {
                    if let SsaInst::MakeImmortal { obj } | SsaInst::MakeCyclic { obj } = inst {
                        immortal_vregs.insert(*obj);
                    }
                }
            }
            for bb in &func.blocks {
                for inst in &bb.insts {
                    match inst {
                        SsaInst::ConstStr { text, .. } if !offsets.contains_key(text) => {
                            let off = bytes.len();
                            offsets.insert(text, off);
                            // Header: [rc=i32::MAX, tag=TAG_STRING, byte_len, 0] + UTF-8 + 8-byte pad
                            bytes.extend_from_slice(&i32::MAX.to_le_bytes());
                            bytes.extend_from_slice(&TAG_STRING.to_le_bytes());
                            let raw = text.as_bytes();
                            bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
                            bytes.extend_from_slice(&0u32.to_le_bytes());
                            bytes.extend_from_slice(raw);
                            while !bytes.len().is_multiple_of(8) {
                                bytes.push(0);
                            }
                        }
                        SsaInst::BigIntLit { neg, words, .. } => {
                            let mut trimmed = words.clone();
                            while let Some(&0) = trimmed.last() {
                                trimmed.pop();
                            }
                            if small_int_imm_native(*neg, &trimmed).is_none() {
                                let key = (*neg, trimmed.clone());
                                if let std::collections::btree_map::Entry::Vacant(e) =
                                    bigint_offsets.entry(key)
                                {
                                    let off = bytes.len();
                                    e.insert(off);
                                    let hdr = (trimmed.len() as u32) | (u32::from(*neg) << 31);
                                    bytes.extend_from_slice(&i32::MAX.to_le_bytes());
                                    bytes.extend_from_slice(&TAG_BIGINT.to_le_bytes());
                                    bytes.extend_from_slice(&hdr.to_le_bytes());
                                    bytes.extend_from_slice(&0u32.to_le_bytes());
                                    for w in trimmed {
                                        bytes.extend_from_slice(&w.to_le_bytes());
                                    }
                                }
                            }
                        }
                        SsaInst::MakeClosure {
                            dst,
                            func: target,
                            captures,
                        } if captures.is_empty()
                            && !immortal_vregs.contains(*dst)
                            && !closure_data_offsets.contains_key(target) =>
                        {
                            if let Some(meta) = fn_lookup.get(target)
                                && meta.adapter_idx.is_some()
                            {
                                let off = NATIVE_DATA_SIZE + closure_data_offsets.len() * 32;
                                closure_data_offsets.insert(target, off);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let cyclic = collect_cyclic_report_tables(program, &mut bytes, closure_data_offsets.len());
        let runtime_fail_msgs = reachable_runtime_failures(program)
            .into_iter()
            .map(|k| {
                let (off, len) = push_rodata_bytes(&mut bytes, k.message().as_bytes());
                (k, off, len)
            })
            .collect();
        let mut pool = Self {
            bytes,
            offsets,
            bigint_offsets,
            closure_data_offsets,
            cyclic,
            runtime_fail_msgs,
            cycle_state: None,
            bounce_slot: None,
            thunk_wait: None,
            safepoint_state: None,
            safepoint_fn: None,
        };
        // After everything else, so that programs without a candidate keep their layout.
        if program_has_candidates(program, count_refs) {
            pool.cycle_state = Some(pool.data_size());
        }
        if let Some(size) = mimoid_ir::mssa::bounce_slot_bytes(program) {
            pool.bounce_slot = Some((pool.data_size(), size));
        }
        if program
            .host_effects
            .iter()
            .any(|h| h.op == THREAD_FORK_EFFECT)
        {
            pool.thunk_wait = Some(pool.data_size());
        }
        if safepoints {
            pool.safepoint_state = Some(pool.data_size());
            if program_has_safepoints(program) {
                pool.safepoint_fn = Some(pool.data_size());
            }
        }
        pool
    }
}

/// Failures the program can report: those of its `SsaTerm::RuntimeFail` blocks (root ADR 0163).
pub(crate) fn reachable_runtime_failures(program: &SsaProgram) -> Vec<RuntimeFailure> {
    let in_blocks = |kind: RuntimeFailure| {
        program.funcs.iter().any(|f| {
            f.blocks
                .iter()
                .any(|b| matches!(b.term, SsaTerm::RuntimeFail { code } if code == kind))
        })
    };
    RuntimeFailure::ALL
        .into_iter()
        .filter(|&k| in_blocks(k))
        .collect()
}

/// Returns `true` if any function in `program` contains `SsaInst::Safepoint` (root ADR 0250).
pub(crate) fn program_has_safepoints(program: &SsaProgram) -> bool {
    program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, SsaInst::Safepoint))
}

fn program_has_thunks(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::AllocThunk { .. } | SsaInst::Force { .. }))
        })
    })
}

fn push_rodata_bytes(bytes: &mut Vec<u8>, raw: &[u8]) -> (usize, usize) {
    let off = bytes.len();
    bytes.extend_from_slice(raw);
    while !bytes.len().is_multiple_of(8) {
        bytes.push(0);
    }
    (off, raw.len())
}

fn collect_cyclic_report_tables(
    program: &SsaProgram,
    bytes: &mut Vec<u8>,
    closure_count: usize,
) -> CyclicReportTables {
    let func_names: BTreeSet<&str> = program.funcs.iter().map(|f| f.name.as_str()).collect();
    let caf_base = NATIVE_DATA_SIZE + closure_count * 32;
    let caf_cells: Vec<NativeCafCell> = program
        .cafs
        .iter()
        .filter(|c| func_names.contains(caf_entry_name(&c.func).as_str()))
        .enumerate()
        .map(|(k, c)| NativeCafCell {
            func: c.func.clone(),
            data_off: caf_base + k * CAF_CELL_BYTES,
            origin: c.origin.map(|o| o.0),
        })
        .collect();
    if !program_has_thunks(program) && caf_cells.is_empty() {
        return CyclicReportTables {
            caf_cells,
            ..CyclicReportTables::default()
        };
    }
    let origin_msgs = program
        .origins
        .iter()
        .map(|o| push_rodata_bytes(bytes, o.cyclic_message.as_bytes()))
        .collect();
    let default_msg = push_rodata_bytes(bytes, DEFAULT_CYCLIC_MESSAGE.as_bytes());
    let thunk_origins = program
        .thunk_origins
        .iter()
        .filter(|(name, _)| func_names.contains(name.as_str()))
        .map(|(name, o)| (name.clone(), o.0))
        .collect();
    CyclicReportTables {
        origin_msgs,
        default_msg,
        thunk_origins,
        caf_cells,
    }
}

/// The host effects that an executable without C does not have, with the functions of the Haskell
/// library that use them (ADR 0196).
const EFFECTS_WITH_C: &[(&str, &str)] = &[
    (
        "rt_hopen",
        "openFile, openBinaryFile, withFile, withBinaryFile, writeFile or appendFile",
    ),
    (
        "rt_hclose",
        "hClose or a function that reads a handle to its end",
    ),
    ("rt_hcheck", "hFlush or hSetBuffering with other files"),
    ("rt_hwait", "hWaitForInput"),
    ("rt_handle_encoding", "hSetEncoding or hSetBinaryMode"),
    ("rt_handle_set_encoding", "hSetEncoding or hSetBinaryMode"),
    ("rt_arg_into", "getArgs or getProgName"),
    ("rt_env_into", "lookupEnv or getEnv"),
    ("rt_thread_fork", "forkIO or forkFinally"),
    ("rt_thread_delay", "threadDelay"),
    ("rt_proc_spawn", "createProcess"),
    ("rt_proc_wait", "waitForProcess"),
    ("rt_proc_signal", "terminateProcess"),
    ("rt_pipe", "createPipe"),
    ("rt_getpid", "getCurrentPid"),
    (
        "rt_path_stat",
        "doesDirectoryExist, doesPathExist or another function that reads the state of a path",
    ),
    ("rt_path_access", "getPermissions"),
    ("rt_path_mkdir", "createDirectory"),
    ("rt_koka_ensure_dir", "ensure-dir"),
    ("rt_path_unlink", "removeFile"),
    ("rt_path_rmdir", "removeDirectory"),
    (
        "rt_path_rename",
        "renamePath, renameFile or renameDirectory",
    ),
    ("rt_path_chmod", "setPermissions"),
    ("rt_path_symlink", "createFileLink or createDirectoryLink"),
    ("rt_path_copy", "copyFile"),
    ("rt_dir_into", "listDirectory or getDirectoryContents"),
    (
        "rt_readlink_into",
        "getSymbolicLinkTarget or canonicalizePath",
    ),
    ("rt_realpath_into", "canonicalizePath"),
    ("rt_cwd_into", "getCurrentDirectory or makeAbsolute"),
    ("rt_chdir", "setCurrentDirectory"),
    ("rt_home_into", "getHomeDirectory"),
];

/// Refuses an executable without C whose program needs an effect that only the C host has.
fn check_standalone_host_effects(
    host_indices: &BTreeMap<(Option<String>, String), usize>,
) -> Result<(), LowerError> {
    let missing = EFFECTS_WITH_C
        .iter()
        .find(|(op, _)| host_indices.contains_key(&(None, (*op).to_owned())));
    match missing {
        None => Ok(()),
        Some((op, functions)) => Err(LowerError::new(format!(
            "an executable that is not linked with C cannot use {functions} (host effect '{op}')"
        ))),
    }
}

pub fn emit_native(
    program: &SsaProgram,
    target: TargetTriple,
    emit: EmitKind,
) -> Result<Vec<u8>, LowerError> {
    let opts = CompileOptions {
        target,
        emit,
        ..CompileOptions::default()
    };
    emit_native_with_options(program, &opts, &AbiManifest::default())
}

/// Summarizes native `.text`/`.rodata`/`.data` sizes, AArch64 metrics, and 6-way symbol categories.
#[must_use]
pub fn profile_native_object(obj: &NativeObject, target: TargetTriple) -> NativeArtifactProfile {
    let aarch64_metrics = match target {
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu => {
            Some(measure_aarch64_text_metrics(&obj.text))
        }
        _ => None,
    };

    let mut ordered: Vec<(usize, usize, &str)> = obj
        .symbols
        .iter()
        .enumerate()
        .map(|(idx, s)| (s.offset, idx, s.name.as_str()))
        .collect();
    ordered.sort_by_key(|&(offset, idx, _)| (offset, idx));

    let mut unique: Vec<(usize, &str)> = Vec::with_capacity(ordered.len());
    for (offset, _, name) in ordered {
        if unique
            .last()
            .is_some_and(|&(prev_off, _)| prev_off == offset)
        {
            continue;
        }
        unique.push((offset, name));
    }

    let mut categories = NativeSymbolCategories::default();
    for (i, &(offset, name)) in unique.iter().enumerate() {
        let end = unique.get(i + 1).map_or(obj.text.len(), |&(next_off, _)| {
            next_off.min(obj.text.len())
        });
        let bytes = end.saturating_sub(offset.min(obj.text.len()));
        let bucket = if obj.entry_offset == Some(offset)
            || name.starts_with("__mimoid_adapter_")
            || name.starts_with("__mimoid_bounce_adapter_")
        {
            if obj.entry_offset == Some(offset) {
                &mut categories.runtime_or_entry
            } else {
                &mut categories.adapter
            }
        } else if name.starts_with("__mimoid_thunk_") || name.starts_with("___mimoid_thunk_") {
            &mut categories.thunk
        } else if name.starts_with("__mimoid_") || name.starts_with("___mimoid_") {
            &mut categories.runtime_or_entry
        } else if name.ends_with("__1direct") {
            &mut categories.direct_rec
        } else if name.ends_with("__1cps")
            || name.contains("__tramp_")
            || name.contains("__1tramp_")
        {
            &mut categories.cps_tramp
        } else {
            &mut categories.user
        };
        bucket.symbols += 1;
        bucket.bytes += bytes;
    }

    NativeArtifactProfile {
        text_bytes: obj.text.len(),
        rodata_bytes: obj.rodata.len(),
        data_bytes: obj.data_size,
        total_symbols: unique.len(),
        aarch64_metrics,
        categories,
    }
}

pub fn emit_native_with_options(
    program: &SsaProgram,
    opts: &CompileOptions,
    abi: &AbiManifest,
) -> Result<Vec<u8>, LowerError> {
    emit_native_with_options_profiled(program, opts, abi, false).map(|(bytes, _)| bytes)
}

fn should_use_full_linker(opts: &CompileOptions) -> bool {
    let l = &opts.link_options;
    matches!(
        opts.emit,
        EmitKind::Auto | EmitKind::Exe | EmitKind::SharedLib
    ) && (!l.link_inputs.is_empty()
        || !l.library_paths.is_empty()
        || !l.libraries.is_empty()
        || l.gc_sections
        || l.icf != linker::IcfMode::None)
}

fn link_object_with_options(
    obj: NativeObject,
    format: linker::LinkTargetFormat,
    opts: &CompileOptions,
) -> Result<Vec<u8>, LowerError> {
    let mut inputs = Vec::with_capacity(1 + opts.link_options.link_inputs.len());
    inputs.push(linker::LinkInput::InMemory(obj));
    for path in &opts.link_options.link_inputs {
        let data = std::fs::read(path)
            .map_err(|e| LowerError::new(format!("failed to read link input '{path}': {e}")))?;
        inputs.push(linker::LinkInput::Bytes {
            name: path.clone(),
            data,
        });
    }
    let output_kind = if opts.emit == EmitKind::SharedLib {
        linker::LinkOutputKind::SharedLibrary
    } else if !opts.link_options.libraries.is_empty() {
        linker::LinkOutputKind::DynamicExecutable
    } else {
        linker::LinkOutputKind::StaticExecutable
    };
    let entry_symbol = if format == linker::LinkTargetFormat::MachoArm64 {
        "_main".to_owned()
    } else {
        "_start".to_owned()
    };
    let cfg = linker::LinkConfig {
        format,
        output_kind,
        entry_symbol,
        gc_sections: opts.link_options.gc_sections,
        icf: opts.link_options.icf,
        library_paths: opts.link_options.library_paths.clone(),
        libraries: opts.link_options.libraries.clone(),
        syslibroot: opts.link_options.syslibroot.clone(),
    };
    linker::link(&inputs, &cfg).map_err(|e| LowerError::new(e.to_string()))
}

/// Emits native code and, when `collect_profile` is `true`, returns [`NativeArtifactProfile`].
pub fn emit_native_with_options_profiled(
    program: &SsaProgram,
    opts: &CompileOptions,
    _abi: &AbiManifest,
    collect_profile: bool,
) -> Result<(Vec<u8>, Option<NativeArtifactProfile>), LowerError> {
    opts.check_run_stack_bytes()
        .and_then(|()| opts.check_exit_on_runtime_failure())
        .map_err(LowerError::new)?;
    let target = opts.target;
    let emit = opts.emit;
    let as_exe = matches!(emit, EmitKind::Auto | EmitKind::Exe);
    let use_full = should_use_full_linker(opts);
    match target {
        TargetTriple::Aarch64AppleDarwin => {
            let obj = aarch64::emit_aarch64_program_with_options(
                program,
                NativeOsKind::Darwin,
                opts,
                as_exe,
            )?;
            let prof = collect_profile.then(|| profile_native_object(&obj, target));
            let bytes = if use_full {
                link_object_with_options(obj, linker::LinkTargetFormat::MachoArm64, opts)?
            } else {
                match emit {
                    EmitKind::Auto | EmitKind::Exe => macho::emit_macho_exe(&obj),
                    EmitKind::Obj => macho::emit_macho_obj(&obj),
                    EmitKind::StaticLib => {
                        let o = macho::emit_macho_obj(&obj);
                        build_ar_archive(&o, &obj, true)
                    }
                    EmitKind::SharedLib => macho::emit_macho_dylib(&obj),
                }
            };
            Ok((bytes, prof))
        }
        TargetTriple::Aarch64UnknownLinuxGnu => {
            let obj = aarch64::emit_aarch64_program_with_options(
                program,
                NativeOsKind::LinuxGnu,
                opts,
                as_exe,
            )?;
            let prof = collect_profile.then(|| profile_native_object(&obj, target));
            let bytes = if use_full {
                link_object_with_options(obj, linker::LinkTargetFormat::Elf64Aarch64, opts)?
            } else {
                match emit {
                    EmitKind::Auto | EmitKind::Exe => {
                        elf::emit_elf_exe(&obj, elf::ElfMachine::Aarch64, NativeOsKind::LinuxGnu)
                    }
                    EmitKind::Obj => {
                        elf::emit_elf_obj(&obj, elf::ElfMachine::Aarch64, NativeOsKind::LinuxGnu)
                    }
                    EmitKind::StaticLib => {
                        let o = elf::emit_elf_obj(
                            &obj,
                            elf::ElfMachine::Aarch64,
                            NativeOsKind::LinuxGnu,
                        );
                        build_ar_archive(&o, &obj, false)
                    }
                    EmitKind::SharedLib => {
                        elf::emit_elf_dylib(&obj, elf::ElfMachine::Aarch64, NativeOsKind::LinuxGnu)
                    }
                }
            };
            Ok((bytes, prof))
        }
        TargetTriple::X86_64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxMusl => {
            let os = if target == TargetTriple::X86_64UnknownLinuxMusl {
                NativeOsKind::LinuxMusl
            } else {
                NativeOsKind::LinuxGnu
            };
            let obj = x86_64::emit_x86_64_program_with_options(program, os, opts, as_exe)?;
            let prof = collect_profile.then(|| profile_native_object(&obj, target));
            let bytes = if use_full {
                link_object_with_options(obj, linker::LinkTargetFormat::Elf64X86_64, opts)?
            } else {
                match emit {
                    EmitKind::Auto | EmitKind::Exe => {
                        elf::emit_elf_exe(&obj, elf::ElfMachine::X86_64, os)
                    }
                    EmitKind::Obj => elf::emit_elf_obj(&obj, elf::ElfMachine::X86_64, os),
                    EmitKind::StaticLib => {
                        let o = elf::emit_elf_obj(&obj, elf::ElfMachine::X86_64, os);
                        build_ar_archive(&o, &obj, false)
                    }
                    EmitKind::SharedLib => elf::emit_elf_dylib(&obj, elf::ElfMachine::X86_64, os),
                }
            };
            Ok((bytes, prof))
        }
        TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => {
            let os = if target == TargetTriple::X86_64PcWindowsMsvc {
                NativeOsKind::WindowsMsvc
            } else {
                NativeOsKind::WindowsGnu
            };
            let obj = x86_64::emit_x86_64_program_with_options(
                program,
                os,
                opts,
                as_exe || emit == EmitKind::SharedLib,
            )?;
            let prof = collect_profile.then(|| profile_native_object(&obj, target));
            let coff_bytes = coff::emit_coff_obj(&obj, os);
            let bytes = match emit {
                EmitKind::Obj => coff_bytes,
                EmitKind::StaticLib => {
                    build_ar_archive_named(&coff_bytes, &obj, false, "mimoid_mod.obj/")
                }
                EmitKind::Auto | EmitKind::Exe => link_windows_coff(&coff_bytes, os, opts, false)?,
                EmitKind::SharedLib => link_windows_coff(&coff_bytes, os, opts, true)?,
            };
            Ok((bytes, prof))
        }
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => Err(LowerError::new("not a native target")),
    }
}

const AR_HEADER_LEN: usize = 60;

fn push_ar_header(out: &mut Vec<u8>, name: &str, size: usize) {
    let hdr = format!("{name:<16}0           0     0     100644  {size:<10}`\n");
    debug_assert_eq!(hdr.len(), AR_HEADER_LEN);
    out.extend_from_slice(hdr.as_bytes());
}

fn darwin_ar_name_len(name: &str) -> usize {
    (AR_HEADER_LEN + name.len()).next_multiple_of(8) - AR_HEADER_LEN
}

fn push_darwin_ar_member(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    // Darwin uses BSD extended names to align the payload. The member's
    // declared size includes the inline name and the padding after the payload.
    debug_assert!(out.len().is_multiple_of(8));
    let name_len = darwin_ar_name_len(name);
    let data_len = data.len().next_multiple_of(8);
    push_ar_header(out, &format!("#1/{name_len}"), name_len + data_len);
    out.extend_from_slice(name.as_bytes());
    out.resize(out.len() + name_len - name.len(), 0);
    out.extend_from_slice(data);
    out.resize(out.len() + data_len - data.len(), b'\n');
}

fn build_ar_archive(obj_bytes: &[u8], obj: &NativeObject, darwin: bool) -> Vec<u8> {
    build_ar_archive_named(
        obj_bytes,
        obj,
        darwin,
        if darwin {
            "mimoid_mod.o"
        } else {
            "mimoid_mod.o/"
        },
    )
}

fn build_ar_archive_named(
    obj_bytes: &[u8],
    obj: &NativeObject,
    darwin: bool,
    member_name: &str,
) -> Vec<u8> {
    let globals: Vec<&str> = obj
        .symbols
        .iter()
        .filter(|s| s.is_global)
        .map(|s| s.name.as_str())
        .collect();
    let mut out = Vec::with_capacity(obj_bytes.len() + 256);
    out.extend_from_slice(b"!<arch>\n");

    let mut symtab_body = Vec::new();
    if darwin {
        let sym_member_name = "__.SYMDEF";
        let mut strtab = Vec::new();
        let mut str_offs = Vec::with_capacity(globals.len());
        for g in &globals {
            str_offs.push(strtab.len() as u32);
            strtab.extend_from_slice(g.as_bytes());
            strtab.push(0);
        }
        strtab.resize(strtab.len().next_multiple_of(8), 0);
        let table_bytes = (globals.len() * 8) as u32;
        let sym_body_len = 4 + table_bytes as usize + 4 + strtab.len();
        let member_hdr_off = (out.len()
            + AR_HEADER_LEN
            + darwin_ar_name_len(sym_member_name)
            + sym_body_len.next_multiple_of(8)) as u32;
        symtab_body.extend_from_slice(&table_bytes.to_le_bytes());
        for &so in &str_offs {
            symtab_body.extend_from_slice(&so.to_le_bytes());
            symtab_body.extend_from_slice(&member_hdr_off.to_le_bytes());
        }
        symtab_body.extend_from_slice(&(strtab.len() as u32).to_le_bytes());
        symtab_body.extend_from_slice(&strtab);

        push_darwin_ar_member(&mut out, sym_member_name, &symtab_body);
        push_darwin_ar_member(&mut out, "mimoid_mod.o", obj_bytes);
        return out;
    }

    let mut strtab = Vec::new();
    for g in &globals {
        strtab.extend_from_slice(g.as_bytes());
        strtab.push(0);
    }
    let sym_body_len = 4 + globals.len() * 4 + strtab.len();
    let member_hdr_off = (out.len() + AR_HEADER_LEN + sym_body_len.next_multiple_of(2)) as u32;
    symtab_body.extend_from_slice(&(globals.len() as u32).to_be_bytes());
    for _ in &globals {
        symtab_body.extend_from_slice(&member_hdr_off.to_be_bytes());
    }
    symtab_body.extend_from_slice(&strtab);

    push_ar_header(&mut out, "/", symtab_body.len());
    out.extend_from_slice(&symtab_body);
    if !symtab_body.len().is_multiple_of(2) {
        out.push(b'\n');
    }
    push_ar_header(&mut out, member_name, obj_bytes.len());
    out.extend_from_slice(obj_bytes);
    if !obj_bytes.len().is_multiple_of(2) {
        out.push(b'\n');
    }
    out
}

/// Pure-Rust SHA-256 used for ad-hoc Mach-O `LC_CODE_SIGNATURE` CodeDirectory hashes.
pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut digest = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        digest[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

struct TempLinkGuard(Vec<std::path::PathBuf>);

impl Drop for TempLinkGuard {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn link_windows_coff(
    coff_bytes: &[u8],
    os: NativeOsKind,
    opts: &CompileOptions,
    shared: bool,
) -> Result<Vec<u8>, LowerError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir();
    let obj_path = dir.join(format!("mimoid_win_{pid}_{id}.obj"));
    let out_ext = if shared { "dll" } else { "exe" };
    let out_path = dir.join(format!("mimoid_win_{pid}_{id}.{out_ext}"));
    let _guard = TempLinkGuard(vec![obj_path.clone(), out_path.clone()]);

    std::fs::write(&obj_path, coff_bytes)
        .map_err(|e| LowerError::new(format!("failed to write temporary COFF object: {e}")))?;

    let mut last_err = String::new();
    let run_linker = |bin: &str, args: &[String]| -> Result<Option<Vec<u8>>, LowerError> {
        match std::process::Command::new(bin).args(args).output() {
            Ok(output) if output.status.success() => {
                let bytes = std::fs::read(&out_path).map_err(|e| {
                    LowerError::new(format!("failed to read linked Windows output: {e}"))
                })?;
                Ok(Some(bytes))
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let stdout = String::from_utf8_lossy(&output.stdout);
                Err(LowerError::new(format!(
                    "Windows linker '{bin}' failed ({}): {}{}",
                    output.status, stdout, stderr
                )))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(LowerError::new(format!(
                "failed to invoke Windows linker '{bin}': {e}"
            ))),
        }
    };

    let obj_str = obj_path.to_string_lossy().into_owned();
    let out_str = out_path.to_string_lossy().into_owned();

    if os == NativeOsKind::WindowsMsvc {
        let mut args = vec!["/nologo".to_owned()];
        if shared {
            args.push("/dll".to_owned());
            args.push("/noentry".to_owned());
        } else {
            args.push("/entry:_start".to_owned());
            args.push("/subsystem:console".to_owned());
        }
        args.push(format!("/out:{out_str}"));
        args.push(obj_str.clone());
        args.extend(opts.link_options.link_inputs.iter().cloned());
        for p in &opts.link_options.library_paths {
            args.push(format!("/LIBPATH:{p}"));
        }
        for l in &opts.link_options.libraries {
            args.push(if l.ends_with(".lib") {
                l.clone()
            } else {
                format!("{l}.lib")
            });
        }
        args.push("kernel32.lib".to_owned());
        if shared {
            args.push("ucrt.lib".to_owned());
            args.push("msvcrt.lib".to_owned());
        }

        let candidates: &[&str] = if cfg!(target_os = "windows") {
            &["lld-link", "link.exe"]
        } else {
            &["lld-link"]
        };
        for bin in candidates {
            match run_linker(bin, &args) {
                Ok(Some(bytes)) => return Ok(bytes),
                Ok(None) => continue,
                Err(e) => last_err = e.to_string(),
            }
        }
    } else {
        let mut args = Vec::new();
        if shared {
            args.push("-shared".to_owned());
        } else {
            args.push("-nostdlib".to_owned());
            args.push("-Wl,-e,_start".to_owned());
        }
        args.push(obj_str);
        args.extend(opts.link_options.link_inputs.iter().cloned());
        for p in &opts.link_options.library_paths {
            args.push(format!("-L{p}"));
        }
        for l in &opts.link_options.libraries {
            args.push(format!("-l{l}"));
        }
        args.push("-lkernel32".to_owned());
        args.push("-o".to_owned());
        args.push(out_str);

        let candidates: &[&str] = if cfg!(target_os = "windows") {
            &["gcc", "x86_64-w64-mingw32-gcc", "clang"]
        } else {
            &["x86_64-w64-mingw32-gcc", "clang"]
        };
        for bin in candidates {
            let mut full_args = Vec::new();
            if *bin == "clang" {
                full_args.push("--target=x86_64-pc-windows-gnu".to_owned());
            }
            full_args.extend(args.iter().cloned());
            match run_linker(bin, &full_args) {
                Ok(Some(bytes)) => return Ok(bytes),
                Ok(None) => continue,
                Err(e) => last_err = e.to_string(),
            }
        }
    }

    if last_err.is_empty() {
        Err(LowerError::new(format!(
            "no Windows linker found for {os:?} (install lld-link, MSVC link.exe, or mingw-w64 gcc)"
        )))
    } else {
        Err(LowerError::new(last_err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_ir::mcore::Purity;
    use mimoid_ir::mssa::SsaBlock;

    /// The memory of a constructor on the stack is in use while the constructor that reuses it is.
    #[test]
    fn adr0174_i1_a_reused_constructor_keeps_its_memory() {
        let local = |dst, field| SsaInst::AllocCon {
            dst,
            tag: 1,
            fields: vec![field],
            is_local: true,
        };
        let reuse = |token| SsaInst::AllocReuse {
            dst: 3,
            token,
            tag: 1,
            fields: vec![0],
            guaranteed_unique: true,
        };
        let taken = SsaInst::DropReuse {
            dst_token: 2,
            src: 1,
            arity: 1,
        };
        for reused in [vec![reuse(1)], vec![taken, reuse(2)]] {
            let mut insts = vec![local(1, 0)];
            insts.extend(reused);
            insts.extend([local(4, 0), SsaInst::Drop { src: 4 }]);
            let func = SsaFunc {
                name: "reuse".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts,
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 5,
                vreg_types: vec![ValType::Unknown; 5],
                ret_type: ValType::Unknown,
                purity: Purity::TotalPure,
            };
            // The first constructor ends where the second starts, and the second is read last.
            let plan = RegAllocPlan {
                locs: Vec::new(),
                used_callee: Vec::new(),
                spill_count: 0,
                intervals: vec![(0, 9), (1, 2), (2, 3), (3, 8), (5, 6)],
            };
            let (offsets, total) = pack_local_alloc_slots(&func, &plan);
            assert_ne!(offsets[&1], offsets[&4]);
            assert_eq!(total, 48);
        }
    }

    #[test]
    fn adr0191_i4_error_values_match_and_are_distinct() {
        let mut codes = std::collections::BTreeSet::new();
        for kind in RuntimeFailure::ALL {
            let code = kind.error_code();
            assert_eq!(native_runtime_fail_code(kind), u64::from(code), "{kind:?}");
            let prefix = format!("mimoid: runtime error {code}: ");
            assert!(kind.message().starts_with(&prefix), "{kind:?}");
            assert!(codes.insert(code), "{kind:?} reuses {code}");
        }
        assert!(codes.contains(&13), "{codes:?}");
    }

    #[test]
    fn adr0018_i5_darwin_archive_has_aligned_members_and_symbol_offsets() {
        let obj = NativeObject {
            text: vec![],
            rodata: vec![],
            data_size: 0,
            symbols: vec![NativeSymbol {
                name: "_exported".to_owned(),
                offset: 0,
                is_global: true,
            }],
            relocs: vec![],
            extern_imports: vec![],
            entry_offset: None,
        };
        let obj_bytes = [0xA5; 13];
        let archive = build_ar_archive(&obj_bytes, &obj, true);
        assert_eq!(&archive[..8], b"!<arch>\n");

        let read_member = |header_offset: usize, expected_name: &[u8]| {
            let header = &archive[header_offset..header_offset + 60];
            let name_len: usize = std::str::from_utf8(&header[..16])
                .unwrap()
                .trim_end()
                .strip_prefix("#1/")
                .expect("Darwin member needs a BSD extended name")
                .parse()
                .unwrap();
            let size: usize = std::str::from_utf8(&header[48..58])
                .unwrap()
                .trim_end()
                .parse()
                .unwrap();
            let name_offset = header_offset + 60;
            let payload_offset = name_offset + name_len;
            let end = name_offset + size;
            assert!(archive[name_offset..payload_offset].starts_with(expected_name));
            assert!(
                archive[name_offset + expected_name.len()..payload_offset]
                    .iter()
                    .all(|&byte| byte == 0)
            );
            assert_eq!(payload_offset % 8, 0);
            assert_eq!(end % 8, 0);
            (&archive[payload_offset..end], end)
        };

        let (index, object_header) = read_member(8, b"__.SYMDEF");
        let index_word = |offset| u32::from_le_bytes(index[offset..offset + 4].try_into().unwrap());
        assert_eq!(index_word(0), 8);
        assert_eq!(index_word(4), 0);
        assert_eq!(index_word(8) as usize, object_header);
        assert!(index[16..].starts_with(b"_exported\0"));

        let (payload, archive_end) = read_member(object_header, b"mimoid_mod.o");
        assert_eq!(payload.len(), 16);
        assert_eq!(&payload[..obj_bytes.len()], &obj_bytes);
        assert_eq!(archive_end, archive.len());
    }

    mod adr0459 {
        use super::*;
        use mimoid_ir::AbiManifest;
        use mimoid_ir::mcore::{CoreHostEffect, Purity};
        use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaTerm};
        use std::collections::{BTreeMap, BTreeSet};
        use std::fs;
        use std::path::{Path, PathBuf};
        use std::process::Command;

        fn thread_program() -> SsaProgram {
            let main_fn = SsaFunc {
                name: "entry".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                purity: Purity::TotalPure,
                ret_type: ValType::SmallInt,
                num_vregs: 1,
                vreg_types: vec![ValType::SmallInt],
                step_func: None,
                returns_bounce: false,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::ConstInt { dst: 0, val: 1 }],
                    term: SsaTerm::Return { val: 0 },
                }],
            };
            SsaProgram {
                closure_cycles: Default::default(),
                origins: Vec::new(),
                thunk_origins: Default::default(),
                cafs: Vec::new(),
                funcs: vec![main_fn],
                ctors: BTreeMap::new(),
                host_effects: vec![CoreHostEffect {
                    eff: None,
                    op: THREAD_FORK_EFFECT.to_owned(),
                    params: vec![ValType::HeapPtr],
                    ret: ValType::SmallInt,
                    purity: Purity::MutOrHostEffect,
                    import_module: None,
                    import_name: None,
                    metered: false,
                }],
                reachable_ctors: None,
            }
        }

        fn lib_opts(target: TargetTriple, safepoints: bool) -> CompileOptions {
            CompileOptions {
                target,
                emit: EmitKind::StaticLib,
                safepoints,
                ..CompileOptions::for_embedding()
            }
        }

        fn emit_object(program: &SsaProgram, opts: &CompileOptions) -> (RodataPool, NativeObject) {
            let fn_lookup = NativeFuncLookup::from_program(program);
            let rodata = RodataPool::collect(
                program,
                &fn_lookup,
                opts.counts_mutable_cells(),
                opts.safepoints,
            );
            let obj = match opts.target {
                TargetTriple::Aarch64AppleDarwin => aarch64::emit_aarch64_program_with_options(
                    program,
                    NativeOsKind::Darwin,
                    opts,
                    false,
                ),
                TargetTriple::Aarch64UnknownLinuxGnu => aarch64::emit_aarch64_program_with_options(
                    program,
                    NativeOsKind::LinuxGnu,
                    opts,
                    false,
                ),
                TargetTriple::X86_64UnknownLinuxGnu => x86_64::emit_x86_64_program_with_options(
                    program,
                    NativeOsKind::LinuxGnu,
                    opts,
                    false,
                ),
                TargetTriple::X86_64UnknownLinuxMusl => x86_64::emit_x86_64_program_with_options(
                    program,
                    NativeOsKind::LinuxMusl,
                    opts,
                    false,
                ),
                TargetTriple::X86_64PcWindowsGnu => x86_64::emit_x86_64_program_with_options(
                    program,
                    NativeOsKind::WindowsGnu,
                    opts,
                    false,
                ),
                TargetTriple::X86_64PcWindowsMsvc => x86_64::emit_x86_64_program_with_options(
                    program,
                    NativeOsKind::WindowsMsvc,
                    opts,
                    false,
                ),
                other => panic!("unsupported native target: {other:?}"),
            }
            .expect("emit native object");
            (rodata, obj)
        }

        fn sym_exists(obj: &NativeObject, name: &str) -> bool {
            obj.symbols.iter().any(|s| s.name == name)
        }

        fn global_sym_exists(obj: &NativeObject, name: &str, darwin: bool) -> bool {
            let expected = if darwin {
                format!("_{name}")
            } else {
                name.to_owned()
            };
            obj.symbols
                .iter()
                .any(|s| s.is_global && s.name == expected)
        }

        fn temp_dir(tag: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!(
                "mimoid_adr0459_{tag}_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            dir
        }

        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        fn host_target() -> TargetTriple {
            TargetTriple::Aarch64AppleDarwin
        }
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        fn host_target() -> TargetTriple {
            TargetTriple::Aarch64UnknownLinuxGnu
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        fn host_target() -> TargetTriple {
            TargetTriple::X86_64UnknownLinuxGnu
        }

        fn threads_c_path() -> PathBuf {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../languages/common/src/threads.c")
        }

        fn write_threads_unit(dir: &Path, file_name: &str, extra_body: &str) -> PathBuf {
            let threads_src = fs::read_to_string(threads_c_path()).expect("read threads.c");
            let path = dir.join(file_name);
            let src = format!(
                r#"#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
enum {{ RC_FULL = -6 }};
static void t_sleep(int64_t us) {{ (void)us; }}
{threads_src}
int64_t _hs_run_thread(int64_t a) {{ return a; }}
{extra_body}
"#
            );
            fs::write(&path, src).expect("write threads test unit");
            path
        }

        #[test]
        fn root_adr0459_a1_preserves_default_thread_state_abi() {
            assert!(!CompileOptions::default().safepoints);
            assert_eq!(THREAD_STATE_WORDS.len(), 11);
            assert_eq!(THREAD_STATE_WORDS[9], DATA_OFF_LIB_CALL_DEPTH);
            assert_eq!(THREAD_STATE_WORDS[10], DATA_OFF_CALL_OWNER);
            assert_eq!(DATA_OFF_LIB_CALL_DEPTH, 272);
            assert_eq!(DATA_OFF_CALL_OWNER, 280);
            assert_eq!(thread_state_words(None), THREAD_STATE_WORDS);

            let program = thread_program();
            for target in [
                TargetTriple::Aarch64AppleDarwin,
                TargetTriple::Aarch64UnknownLinuxGnu,
                TargetTriple::X86_64UnknownLinuxGnu,
                TargetTriple::X86_64PcWindowsGnu,
                TargetTriple::X86_64PcWindowsMsvc,
            ] {
                let darwin = target == TargetTriple::Aarch64AppleDarwin;
                let opts_off = lib_opts(target, false);
                let opts_on = lib_opts(target, true);
                let (ro_off, obj_off) = emit_object(&program, &opts_off);
                let (_ro_on, obj_on) = emit_object(&program, &opts_on);

                assert!(ro_off.safepoint_state.is_none(), "{target:?}");
                assert_eq!(obj_off.data_size, NATIVE_DATA_SIZE + 8, "{target:?}");
                assert_eq!(ro_off.data_size(), obj_off.data_size, "{target:?}");
                assert_eq!(
                    obj_on.data_size,
                    obj_off.data_size + SAFEPOINT_STATE_BYTES,
                    "{target:?}"
                );
                assert!(
                    sym_exists(&obj_off, SWAP_THREAD_STATE_SYM),
                    "{target:?}: missing {SWAP_THREAD_STATE_SYM}"
                );
                assert!(
                    global_sym_exists(&obj_off, SWAP_THREAD_STATE_SYM, darwin),
                    "{target:?}: missing global {SWAP_THREAD_STATE_SYM}"
                );
                assert!(
                    !sym_exists(&obj_off, SWAP_THREAD_STATE_SAFEPOINTS_SYM),
                    "{target:?}: unexpected {SWAP_THREAD_STATE_SAFEPOINTS_SYM}"
                );
            }

            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                let dir = temp_dir("a1");
                let target = host_target();
                let opts = lib_opts(target, false);
                let (_, obj) = emit_object(&program, &opts);
                let lib = emit_native_with_options(&program, &opts, &AbiManifest::default())
                    .expect("emit static lib");
                let lib_path = dir.join("libmod.a");
                fs::write(&lib_path, lib).expect("write libmod.a");
                let depth = initial_depth(&opts);
                let c_src = format!(
                    r#"#include <mach-o/getsect.h>
#include <mach-o/ldsyms.h>
#include <stdint.h>
#include <stdio.h>
extern void __mimoid_swap_thread_state(int64_t *save, const int64_t *load);
int main(void) {{
    unsigned long sec_size = 0;
    uint8_t *data = getsectiondata(&_mh_execute_header, "__DATA", "__data", &sec_size);
    if (!data || sec_size != {data_size}UL) {{
        fprintf(stderr, "unexpected data section size: %lu\n", sec_size);
        return 1;
    }}
    const int64_t guard = (int64_t)0x51A7E001C0FFEE55ULL;
    int64_t a[13], b[13], out[13];
    a[0] = guard; a[12] = guard;
    b[0] = guard; b[12] = guard;
    out[0] = guard; out[12] = guard;
    for (int i = 0; i < 11; i++) {{
        a[1 + i] = 1000 + i;
        b[1 + i] = 2000 + i;
        out[1 + i] = -1;
    }}
    __mimoid_swap_thread_state(NULL, &a[1]);
    __mimoid_swap_thread_state(&out[1], &b[1]);
    if (out[0] != guard || out[12] != guard) return 2;
    for (int i = 0; i < 11; i++) if (out[1 + i] != a[1 + i]) return 10 + i;
    __mimoid_swap_thread_state(&out[1], NULL);
    for (int i = 0; i < 11; i++) if (out[1 + i] != b[1 + i]) return 30 + i;
    __mimoid_swap_thread_state(&out[1], &a[1]);
    if (out[0] != guard || out[12] != guard) return 3;
    if (out[1] != (int64_t){depth}LL) return 4;
    for (int i = 1; i < 11; i++) if (out[1 + i] != 0) return 50 + i;
    if (a[0] != guard || a[12] != guard || b[0] != guard || b[12] != guard) return 5;
    return 0;
}}
"#,
                    data_size = obj.data_size,
                    depth = depth,
                );
                let c_path = dir.join("test_a1.c");
                let exe_path = dir.join("test_a1");
                fs::write(&c_path, c_src).expect("write test_a1.c");
                let link = Command::new("cc")
                    .args(["-O2"])
                    .arg(&c_path)
                    .arg(&lib_path)
                    .arg("-o")
                    .arg(&exe_path)
                    .output()
                    .expect("run cc");
                assert!(
                    link.status.success(),
                    "cc failed: {}",
                    String::from_utf8_lossy(&link.stderr)
                );
                let run = Command::new(&exe_path).output().expect("run test_a1");
                let _ = fs::remove_dir_all(&dir);
                assert!(
                    run.status.success(),
                    "test_a1 failed ({}): {}",
                    run.status,
                    String::from_utf8_lossy(&run.stderr)
                );
            }
        }

        #[test]
        fn root_adr0459_a2_swaps_opt_in_thread_state_without_touching_the_request_mark() {
            let program = thread_program();
            for target in [
                TargetTriple::Aarch64AppleDarwin,
                TargetTriple::Aarch64UnknownLinuxGnu,
                TargetTriple::X86_64UnknownLinuxGnu,
                TargetTriple::X86_64PcWindowsGnu,
                TargetTriple::X86_64PcWindowsMsvc,
            ] {
                let darwin = target == TargetTriple::Aarch64AppleDarwin;
                let opts_off = lib_opts(target, false);
                let opts_on = lib_opts(target, true);
                let (_, obj_off) = emit_object(&program, &opts_off);
                let (ro_on, obj_on) = emit_object(&program, &opts_on);

                let base = ro_on.safepoint_state.expect("safepoint_state allocated");
                assert_eq!(base, obj_off.data_size, "{target:?}");
                assert_eq!(base % 8, 0, "{target:?}");
                assert_eq!(obj_on.data_size, base + SAFEPOINT_STATE_BYTES, "{target:?}");

                let words = thread_state_words(Some(base));
                assert_eq!(words.len(), 15, "{target:?}");
                assert_eq!(&words[..11], &THREAD_STATE_WORDS, "{target:?}");
                assert_eq!(
                    &words[11..],
                    &[
                        base + SAFEPOINT_MASK_OFF,
                        base + SAFEPOINT_HOLD_OFF,
                        base + SAFEPOINT_THREAD_OFF,
                        base + SAFEPOINT_EXC_ASYNC_OFF,
                    ],
                    "{target:?}"
                );
                assert!(
                    !words.contains(&(base + SAFEPOINT_REQUEST_OFF)),
                    "{target:?}: request mark must not be swapped"
                );
                assert!(
                    sym_exists(&obj_on, SWAP_THREAD_STATE_SAFEPOINTS_SYM),
                    "{target:?}: missing {SWAP_THREAD_STATE_SAFEPOINTS_SYM}"
                );
                assert!(
                    global_sym_exists(&obj_on, SWAP_THREAD_STATE_SAFEPOINTS_SYM, darwin),
                    "{target:?}: missing global {SWAP_THREAD_STATE_SAFEPOINTS_SYM}"
                );
                assert!(
                    !sym_exists(&obj_on, SWAP_THREAD_STATE_SYM),
                    "{target:?}: unexpected {SWAP_THREAD_STATE_SYM}"
                );
                assert!(
                    obj_on
                        .relocs
                        .iter()
                        .any(|r| r.target == RelocTarget::Data(base)),
                    "{target:?}: expected relocation referencing safepoint_state base {base}"
                );
            }

            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                let dir = temp_dir("a2");
                let target = host_target();
                let opts = lib_opts(target, true);
                let (ro, obj) = emit_object(&program, &opts);
                let base = ro.safepoint_state.unwrap();
                let lib = emit_native_with_options(&program, &opts, &AbiManifest::default())
                    .expect("emit static lib");
                let lib_path = dir.join("libmod.a");
                fs::write(&lib_path, lib).expect("write libmod.a");
                let depth = initial_depth(&opts);
                let word_offs = thread_state_words(Some(base))
                    .iter()
                    .map(|o| o.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let c_src = format!(
                    r#"#include <mach-o/getsect.h>
#include <mach-o/ldsyms.h>
#include <stdint.h>
#include <stdio.h>
extern void __mimoid_swap_thread_state_15(int64_t *save, const int64_t *load);
int main(void) {{
    unsigned long sec_size = 0;
    uint8_t *data = getsectiondata(&_mh_execute_header, "__DATA", "__data", &sec_size);
    if (!data || sec_size != {data_size}UL) {{
        fprintf(stderr, "unexpected data section size: %lu\n", sec_size);
        return 1;
    }}
    static const size_t offs[15] = {{ {word_offs} }};
    const int64_t req_off = {req_off};
    const int64_t mark = (int64_t)0x5AFECAFE12345678ULL;
    const int64_t guard = (int64_t)0xDEADBEEF00C0FFEEULL;
    *(int64_t *)(data + req_off) = mark;

    int64_t a[17], b[17], saved_a[17], saved_b[17], fresh_out[17];
    a[0] = guard; a[16] = guard;
    b[0] = guard; b[16] = guard;
    saved_a[0] = guard; saved_a[16] = guard;
    saved_b[0] = guard; saved_b[16] = guard;
    fresh_out[0] = guard; fresh_out[16] = guard;
    for (int i = 0; i < 15; i++) {{
        a[1 + i] = 10000 + i * 17;
        b[1 + i] = 20000 + i * 23;
        saved_a[1 + i] = -1;
        saved_b[1 + i] = -2;
        fresh_out[1 + i] = -3;
    }}

    /* 1. Load A */
    __mimoid_swap_thread_state_15(NULL, &a[1]);
    if (*(int64_t *)(data + req_off) != mark) return 2;
    for (int i = 0; i < 15; i++) {{
        if (*(int64_t *)(data + offs[i]) != a[1 + i]) return 10 + i;
    }}

    /* 2. Save A, load B */
    __mimoid_swap_thread_state_15(&saved_a[1], &b[1]);
    if (*(int64_t *)(data + req_off) != mark) return 3;
    if (saved_a[0] != guard || saved_a[16] != guard) return 4;
    for (int i = 0; i < 15; i++) {{
        if (saved_a[1 + i] != a[1 + i]) return 30 + i;
        if (*(int64_t *)(data + offs[i]) != b[1 + i]) return 50 + i;
    }}

    /* 3. Save B, fresh init */
    __mimoid_swap_thread_state_15(&saved_b[1], NULL);
    if (*(int64_t *)(data + req_off) != mark) return 5;
    if (saved_b[0] != guard || saved_b[16] != guard) return 6;
    for (int i = 0; i < 15; i++) {{
        if (saved_b[1 + i] != b[1 + i]) return 70 + i;
    }}
    if (*(int64_t *)(data + offs[0]) != (int64_t){depth}LL) return 7;
    for (int i = 1; i < 15; i++) {{
        if (*(int64_t *)(data + offs[i]) != 0) return 90 + i;
    }}

    /* 4. Save fresh, restore A */
    __mimoid_swap_thread_state_15(&fresh_out[1], &a[1]);
    if (*(int64_t *)(data + req_off) != mark) return 8;
    if (fresh_out[0] != guard || fresh_out[16] != guard) return 9;
    if (fresh_out[1] != (int64_t){depth}LL) return 110;
    for (int i = 1; i < 15; i++) {{
        if (fresh_out[1 + i] != 0) return 120 + i;
    }}
    for (int i = 0; i < 15; i++) {{
        if (*(int64_t *)(data + offs[i]) != a[1 + i]) return 140 + i;
    }}
    if (a[0] != guard || a[16] != guard || b[0] != guard || b[16] != guard) return 160;
    return 0;
}}
"#,
                    data_size = obj.data_size,
                    word_offs = word_offs,
                    req_off = base + SAFEPOINT_REQUEST_OFF,
                    depth = depth,
                );
                let c_path = dir.join("test_a2.c");
                let exe_path = dir.join("test_a2");
                fs::write(&c_path, c_src).expect("write test_a2.c");
                let link = Command::new("cc")
                    .args(["-O2"])
                    .arg(&c_path)
                    .arg(&lib_path)
                    .arg("-o")
                    .arg(&exe_path)
                    .output()
                    .expect("run cc");
                assert!(
                    link.status.success(),
                    "cc failed: {}",
                    String::from_utf8_lossy(&link.stderr)
                );
                let run = Command::new(&exe_path).output().expect("run test_a2");
                let _ = fs::remove_dir_all(&dir);
                assert!(
                    run.status.success(),
                    "test_a2 failed ({}): {}",
                    run.status,
                    String::from_utf8_lossy(&run.stderr)
                );
            }
        }

        #[cfg(any(all(target_os = "macos", target_arch = "aarch64"), target_os = "linux"))]
        #[test]
        fn root_adr0459_a3_rejects_mixed_thread_state_layouts() {
            let dir = temp_dir("a3");
            let program = thread_program();
            let target = host_target();

            let opts_11 = lib_opts(target, false);
            let opts_15 = lib_opts(target, true);
            let lib_11_path = dir.join("lib11.a");
            let lib_15_path = dir.join("lib15.a");
            fs::write(
                &lib_11_path,
                emit_native_with_options(&program, &opts_11, &AbiManifest::default())
                    .expect("emit lib11"),
            )
            .expect("write lib11.a");
            fs::write(
                &lib_15_path,
                emit_native_with_options(&program, &opts_15, &AbiManifest::default())
                    .expect("emit lib15"),
            )
            .expect("write lib15.a");

            let unit = write_threads_unit(
                &dir,
                "threads_unit.c",
                r#"int main(void) {
    if (sizeof(t_main.state) != (size_t)T_STATE_WORDS * sizeof(int64_t)) return 1;
    int64_t own[T_STATE_WORDS];
    T_SWAP_THREAD_STATE(own, NULL);
    T_SWAP_THREAD_STATE(t_main.state, own);
    return 0;
}"#,
            );

            // Compile-time rejections for invalid or contradictory definitions.
            for (flags, expected_err) in [
                (&["-DT_STATE_WORDS=13"][..], "unsupported T_STATE_WORDS"),
                (
                    &["-DH_SAFEPOINTS=1", "-DT_STATE_WORDS=11"][..],
                    "H_SAFEPOINTS requires T_STATE_WORDS == 15",
                ),
                (
                    &["-DH_SAFEPOINTS=0", "-DT_STATE_WORDS=15"][..],
                    "T_STATE_WORDS must be 11 when H_SAFEPOINTS is 0",
                ),
            ] {
                let out = Command::new("cc")
                    .args(["-c", "-pthread"])
                    .args(flags)
                    .arg(&unit)
                    .arg("-o")
                    .arg(dir.join("bad.o"))
                    .output()
                    .expect("run cc -c");
                assert!(
                    !out.status.success(),
                    "expected compile failure for {flags:?}"
                );
                let stderr = String::from_utf8_lossy(&out.stderr);
                assert!(
                    stderr.contains(expected_err),
                    "flags {flags:?}: expected `{expected_err}` in stderr: {stderr}"
                );
            }

            // Link-time rejections for mismatched codegen and C runtime word counts.
            for (flags, lib_path, expected_sym) in [
                (
                    &["-DH_SAFEPOINTS=0"][..],
                    &lib_15_path,
                    SWAP_THREAD_STATE_SYM,
                ),
                (
                    &["-DH_SAFEPOINTS=1"][..],
                    &lib_11_path,
                    SWAP_THREAD_STATE_SAFEPOINTS_SYM,
                ),
            ] {
                let out = Command::new("cc")
                    .args(["-O2", "-pthread"])
                    .args(flags)
                    .arg(&unit)
                    .arg(lib_path)
                    .arg("-o")
                    .arg(dir.join("mixed"))
                    .output()
                    .expect("run cc link");
                assert!(
                    !out.status.success(),
                    "expected link failure for {flags:?} with {}",
                    lib_path.display()
                );
                let stderr = String::from_utf8_lossy(&out.stderr);
                assert!(
                    stderr.contains(expected_sym),
                    "expected missing `{expected_sym}` in stderr: {stderr}"
                );
            }

            // Matched 11-word link succeeds.
            let ok_11 = Command::new("cc")
                .args(["-O2", "-pthread", "-DH_SAFEPOINTS=0"])
                .arg(&unit)
                .arg(&lib_11_path)
                .arg("-o")
                .arg(dir.join("ok11"))
                .output()
                .expect("link ok11");
            assert!(
                ok_11.status.success(),
                "ok11 link failed: {}",
                String::from_utf8_lossy(&ok_11.stderr)
            );
            let run_11 = Command::new(dir.join("ok11")).output().expect("run ok11");
            assert!(run_11.status.success(), "ok11 failed: {}", run_11.status);

            // Matched 15-word link succeeds and preserves LIB_CALL_DEPTH & CALL_OWNER across swap.
            let unit_15 = write_threads_unit(
                &dir,
                "threads_15_check.c",
                r#"int main(void) {
    if (T_STATE_WORDS != 15) return 1;
    if (sizeof(t_main.state) != 15 * sizeof(int64_t)) return 2;
    struct thread t1 = {0}, t2 = {0};
    for (int i = 0; i < 15; i++) {
        t1.state[i] = 100 + i;
        t2.state[i] = 200 + i;
    }
    /* Explicit ADR 0193 LIB_CALL_DEPTH (index 9) and ADR 0194 CALL_OWNER (index 10). */
    t1.state[9] = 3;
    t1.state[10] = 11;
    t1.state[11] = 1; /* MASK */
    t1.state[12] = 2; /* HOLD */
    t1.state[13] = 11; /* THREAD */
    t1.state[14] = 1; /* EXC_ASYNC */

    t2.state[9] = 7;
    t2.state[10] = 22;
    t2.state[11] = 2;
    t2.state[12] = 0;
    t2.state[13] = 22;
    t2.state[14] = 0;

    int64_t saved1[15] = {0}, saved2[15] = {0};
    T_SWAP_THREAD_STATE(NULL, t1.state);
    T_SWAP_THREAD_STATE(saved1, t2.state);
    T_SWAP_THREAD_STATE(saved2, saved1);
    int64_t roundtrip1[15] = {0};
    T_SWAP_THREAD_STATE(roundtrip1, NULL);

    if (saved1[9] != 3 || saved1[10] != 11) return 3;
    if (saved2[9] != 7 || saved2[10] != 22) return 4;
    if (roundtrip1[9] != 3 || roundtrip1[10] != 11) return 5;
    for (int i = 11; i < 15; i++) {
        if (saved1[i] != t1.state[i]) return 10 + i;
        if (saved2[i] != t2.state[i]) return 20 + i;
        if (roundtrip1[i] != t1.state[i]) return 30 + i;
    }
    return 0;
}"#,
            );
            let ok_15 = Command::new("cc")
                .args(["-O2", "-pthread", "-DH_SAFEPOINTS=1"])
                .arg(&unit_15)
                .arg(&lib_15_path)
                .arg("-o")
                .arg(dir.join("ok15"))
                .output()
                .expect("link ok15");
            assert!(
                ok_15.status.success(),
                "ok15 link failed: {}",
                String::from_utf8_lossy(&ok_15.stderr)
            );
            let run_15 = Command::new(dir.join("ok15")).output().expect("run ok15");
            let _ = fs::remove_dir_all(&dir);
            assert!(run_15.status.success(), "ok15 failed: {}", run_15.status);
        }
    }
}
