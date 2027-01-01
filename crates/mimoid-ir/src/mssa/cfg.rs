use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Forward {
    Keep,
    Pending(BlockId),
    Visiting,
    Cycle,
    Redirect(BlockId),
}

pub fn compact_cfg(program: &mut SsaProgram) {
    for func in &mut program.funcs {
        compact_func(func);
    }
}

pub(crate) fn compact_func(func: &mut SsaFunc) {
    if func.blocks.len() < 2 {
        return;
    }

    let mut live = compute_reachable_blocks(&func.blocks);
    let forwards = forwarding_targets(func, &live);
    let mut incoming = vec![0; func.blocks.len()];
    for (id, block) in func.blocks.iter_mut().enumerate() {
        if matches!(forwards[id], Forward::Redirect(_)) {
            live[id] = false;
        }
        if live[id] {
            visit_targets_mut(&mut block.term, |target| {
                if let Forward::Redirect(dest) = forwards[*target] {
                    *target = dest;
                }
                incoming[*target] += 1;
            });
        }
    }

    let mut merge_next = vec![None; func.blocks.len()];
    let mut changed = live.iter().any(|&keep| !keep);
    for (id, block) in func.blocks.iter().enumerate() {
        let SsaTerm::Br { target, args } = &block.term else {
            continue;
        };
        let dest = &func.blocks[*target];
        if live[id]
            && *target > id
            && incoming[*target] == 1
            && forwards[id] != Forward::Cycle
            && forwards[*target] != Forward::Cycle
            && args.len() == dest.params.len()
            && args
                .iter()
                .zip(&dest.params)
                .all(|(&arg, &param)| func.vreg_types[arg] == func.vreg_types[param])
        {
            merge_next[id] = Some(*target);
            changed = true;
        }
    }
    if !changed {
        return;
    }

    let mut old_blocks: Vec<_> = std::mem::take(&mut func.blocks)
        .into_iter()
        .map(Some)
        .collect();
    let mut new_ids = vec![0; old_blocks.len()];
    let mut aliases = None;
    for id in 0..old_blocks.len() {
        if !live[id] {
            continue;
        }
        let Some(mut block) = old_blocks[id].take() else {
            continue;
        };
        let mut end = id;
        while let Some(target) = merge_next[end] {
            // A merge target is later than its source and has only this incoming edge.
            let mut dest = old_blocks[target]
                .take()
                .expect("single incoming merge edge");
            if !dest.params.is_empty() {
                let SsaTerm::Br { args, .. } = &block.term else {
                    unreachable!("merge source is an unconditional branch");
                };
                let aliases =
                    aliases.get_or_insert_with(|| (0..func.num_vregs).collect::<Vec<_>>());
                for (&param, &arg) in dest.params.iter().zip(args) {
                    aliases[param] = arg;
                }
            }
            block.insts.append(&mut dest.insts);
            block.term = dest.term;
            end = target;
        }
        new_ids[id] = func.blocks.len();
        block.id = new_ids[id];
        func.blocks.push(block);
    }

    if let Some(aliases) = &mut aliases {
        for reg in 0..aliases.len() {
            resolve_alias(aliases, reg);
        }
    }
    for block in &mut func.blocks {
        visit_targets_mut(&mut block.term, |target| *target = new_ids[*target]);
        if let Some(aliases) = &aliases {
            for inst in &mut block.insts {
                rewrite_inst_uses_with(inst, |reg| *reg = aliases[*reg]);
            }
            rewrite_term_uses_with(&mut block.term, |reg| *reg = aliases[*reg]);
        }
    }
}

pub(super) fn visit_targets_mut(term: &mut SsaTerm, mut visit: impl FnMut(&mut BlockId)) {
    match term {
        SsaTerm::Br { target, .. } => visit(target),
        SsaTerm::CondBr {
            then_target,
            else_target,
            ..
        } => {
            visit(then_target);
            visit(else_target);
        }
        _ => {}
    }
}

pub(super) fn forwarding_targets(func: &SsaFunc, live: &[bool]) -> Vec<Forward> {
    let mut forwards = vec![Forward::Keep; func.blocks.len()];
    let mut param_owner = None;
    for (id, block) in func.blocks.iter().enumerate().skip(1) {
        let SsaTerm::Br { target, args } = &block.term else {
            continue;
        };
        if live[id] && block.insts.is_empty() && args == &block.params {
            forwards[id] = Forward::Pending(*target);
            if !block.params.is_empty() {
                let owners = param_owner.get_or_insert_with(|| vec![None; func.num_vregs]);
                for &param in &block.params {
                    owners[param] = Some(id);
                }
            }
        }
    }

    if let Some(owners) = param_owner {
        for (id, block) in func.blocks.iter().enumerate() {
            if !live[id] {
                continue;
            }
            for inst in &block.insts {
                for_each_inst_input(inst, |input| {
                    if let Some(owner) = owners[input] {
                        forwards[owner] = Forward::Keep;
                    }
                });
            }
            for input in term_inputs(&block.term) {
                if let Some(owner) = owners[input]
                    && owner != id
                {
                    forwards[owner] = Forward::Keep;
                }
            }
        }
    }

    let mut path = Vec::new();
    for id in 1..forwards.len() {
        if !matches!(forwards[id], Forward::Pending(_)) {
            continue;
        }
        let mut dest = id;
        while let Forward::Pending(next) = forwards[dest] {
            path.push(dest);
            forwards[dest] = Forward::Visiting;
            dest = next;
        }

        if forwards[dest] == Forward::Visiting {
            // The back of the current path is the cycle. Keep it and redirect
            // only the prefix that reaches its entry.
            while let Some(member) = path.pop() {
                forwards[member] = Forward::Cycle;
                if member == dest {
                    break;
                }
            }
        }
        if let Forward::Redirect(final_dest) = forwards[dest] {
            dest = final_dest;
        }
        for member in path.drain(..) {
            forwards[member] = Forward::Redirect(dest);
        }
    }
    forwards
}

pub(super) fn resolve_alias(aliases: &mut [VReg], reg: VReg) {
    let mut root = reg;
    while aliases[root] != root {
        root = aliases[root];
    }
    let mut current = reg;
    while aliases[current] != root {
        let next = aliases[current];
        aliases[current] = root;
        current = next;
    }
}

// --- Integrated CFG optimization passes (root ADR 0150) ---

pub(super) fn if_convert_diamonds(
    func: &mut SsaFunc,
    env: Option<&SsaFuncEnv>,
    stats: &mut OptimizationStats,
) {
    let raw = compute_raw_ints(func, env);
    for bb_idx in 0..func.blocks.len() {
        let SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } = func.blocks[bb_idx].term.clone()
        else {
            continue;
        };
        if !then_args.is_empty() || !else_args.is_empty() || then_target == else_target {
            continue;
        }
        let then_bb = &func.blocks[then_target];
        let else_bb = &func.blocks[else_target];
        let (
            SsaTerm::Br {
                target: jt1,
                args: ja1,
            },
            SsaTerm::Br {
                target: jt2,
                args: ja2,
            },
        ) = (&then_bb.term, &else_bb.term)
        else {
            continue;
        };
        if jt1 != jt2 || ja1.len() != 1 || ja2.len() != 1 {
            continue;
        }
        if !is_pure_inline_block(&then_bb.insts, &raw)
            || !is_pure_inline_block(&else_bb.insts, &raw)
        {
            continue;
        }
        let then_insts = then_bb.insts.clone();
        let else_insts = else_bb.insts.clone();
        let then_val = ja1[0];
        let else_val = ja2[0];
        let join_target = *jt1;
        let dst = func.num_vregs;
        func.num_vregs += 1;
        func.vreg_types.push(ValType::Unknown);

        let cur = &mut func.blocks[bb_idx];
        cur.insts.extend(then_insts);
        cur.insts.extend(else_insts);
        cur.insts.push(SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        });
        cur.term = SsaTerm::Br {
            target: join_target,
            args: vec![dst],
        };
        stats.branches_eliminated += 1;
    }
}

fn is_pure_inline_block(insts: &[SsaInst], raw: &[bool]) -> bool {
    insts.len() <= 2 && insts.iter().all(|i| is_speculatable_inst(i, raw))
}

pub(super) fn term_targets(term: &SsaTerm) -> Vec<BlockId> {
    match term {
        SsaTerm::Br { target, .. } => vec![*target],
        SsaTerm::CondBr {
            then_target,
            else_target,
            ..
        } => vec![*then_target, *else_target],
        _ => Vec::new(),
    }
}

pub(super) fn compute_reachable_blocks(blocks: &[SsaBlock]) -> Vec<bool> {
    let mut reachable = vec![false; blocks.len()];
    if blocks.is_empty() {
        return reachable;
    }
    let mut stack = vec![0usize];
    reachable[0] = true;
    while let Some(bb_idx) = stack.pop() {
        for next in term_targets(&blocks[bb_idx].term) {
            if next < blocks.len() && !reachable[next] {
                reachable[next] = true;
                stack.push(next);
            }
        }
    }
    reachable
}

/// Whether `inst` may run before it is known to be needed: outside its branch or before its
/// loop. An exact `Add`, `Sub`, or `Mul` may stop the program, so it may not (root ADR 0170).
fn is_speculatable_inst(inst: &SsaInst, raw: &[bool]) -> bool {
    let is_raw = |v: &VReg| raw.get(*v).copied().unwrap_or(false);
    match inst {
        SsaInst::BinOp {
            op: PrimOp::Add | PrimOp::Sub | PrimOp::Mul,
            lhs,
            rhs,
            ..
        } => is_raw(lhs) && is_raw(rhs),
        _ => is_reusable_inst(inst),
    }
}

/// Computes which virtual registers surely hold a raw 64-bit integer (root ADR 0170). `env`
/// gives the declared results of calls; without it a call result counts as unknown.
fn compute_raw_ints(func: &SsaFunc, env: Option<&SsaFuncEnv>) -> Vec<bool> {
    let n = func.num_vregs;
    let declared = |v: VReg| func.vreg_types.get(v) == Some(&ValType::Scalar);
    // Start from "raw" and remove registers until nothing changes, so that a loop counter that
    // only depends on itself and raw values stays raw.
    let mut raw = vec![true; n];
    for &p in &func.params {
        raw[p] = declared(p);
    }
    loop {
        let mut changed = false;
        let mut drop_unless = |raw: &mut Vec<bool>, v: VReg, ok: bool| {
            if raw[v] && !ok && !declared(v) {
                raw[v] = false;
                changed = true;
            }
        };
        for bb in &func.blocks {
            for inst in &bb.insts {
                let Some(dst) = inst_dst(inst) else {
                    continue;
                };
                let ok = match inst {
                    SsaInst::ConstInt { .. }
                    | SsaInst::ConstBool { .. }
                    | SsaInst::UntagImm63 { .. }
                    | SsaInst::LoadTag { .. } => true,
                    SsaInst::Copy { src, .. } => raw[*src],
                    SsaInst::Select {
                        then_val, else_val, ..
                    } => raw[*then_val] && raw[*else_val],
                    SsaInst::UnOp { op, arg, .. } => {
                        op.returns_raw_int() || (*op == PrimOp::Neg && raw[*arg])
                    }
                    SsaInst::BinOp { op, lhs, rhs, .. } => {
                        op.returns_raw_int()
                            || (matches!(op, PrimOp::Add | PrimOp::Sub | PrimOp::Mul)
                                && raw[*lhs]
                                && raw[*rhs])
                    }
                    SsaInst::Call { func: callee, .. } => env.is_some_and(|e| e.is_scalar(callee)),
                    _ => false,
                };
                drop_unless(&mut raw, dst, ok);
            }
            let mut pass = |raw: &mut Vec<bool>, target: BlockId, args: &[VReg]| {
                for (&p, &a) in func.blocks[target].params.iter().zip(args) {
                    let ok = raw[a];
                    drop_unless(raw, p, ok);
                }
            };
            match &bb.term {
                SsaTerm::Br { target, args } => pass(&mut raw, *target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    pass(&mut raw, *then_target, then_args);
                    pass(&mut raw, *else_target, else_args);
                }
                _ => {}
            }
        }
        if !changed {
            return raw;
        }
    }
}

/// Whether the result of an earlier, already executed `inst` may stand for a later equal one.
/// Reuse never adds an execution, so exact operations qualify too (root ADR 0170).
fn is_reusable_inst(inst: &SsaInst) -> bool {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::TagImm63 { .. }
        | SsaInst::UntagImm63 { .. }
        | SsaInst::Select { .. }
        | SsaInst::Copy { .. } => true,
        SsaInst::UnOp { op, .. } => matches!(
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
                | PrimOp::ClosureArity
                | PrimOp::StrLen
        ),
        SsaInst::TriOp { .. } => false,
        SsaInst::BinOp { op, .. } => matches!(
            op,
            PrimOp::Add
                | PrimOp::Sub
                | PrimOp::Mul
                | PrimOp::Eq
                | PrimOp::Ne
                | PrimOp::Lt
                | PrimOp::Le
                | PrimOp::Gt
                | PrimOp::Ge
        ),
        _ => false,
    }
}

pub(super) fn inst_dst_mut(inst: &mut SsaInst) -> Option<&mut VReg> {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. }
        | SsaInst::CafRef { dst, .. }
        | SsaInst::HostOpaqueLit { dst, .. }
        | SsaInst::BigIntLit { dst, .. }
        | SsaInst::ConstFloat { dst, .. }
        | SsaInst::TriOp { dst, .. }
        | SsaInst::BytesCopy { dst, .. }
        | SsaInst::BytesFill { dst, .. }
        | SsaInst::BinOp { dst, .. }
        | SsaInst::UnOp { dst, .. }
        | SsaInst::Select { dst, .. }
        | SsaInst::AllocCon { dst, .. }
        | SsaInst::DropReuse { dst_token: dst, .. }
        | SsaInst::AllocReuse { dst, .. }
        | SsaInst::LoadTag { dst, .. }
        | SsaInst::LoadField { dst, .. }
        | SsaInst::Call { dst, .. }
        | SsaInst::MakeClosure { dst, .. }
        | SsaInst::MakeBounceClosure { dst, .. }
        | SsaInst::AllocThunk { dst, .. }
        | SsaInst::Force { dst, .. }
        | SsaInst::ClosureFlags { dst, .. }
        | SsaInst::ApplyClosure { dst, .. }
        | SsaInst::ApplyClosureStep { dst, .. }
        | SsaInst::ApplyBounce { dst, .. }
        | SsaInst::Builtin { dst, .. }
        | SsaInst::HostCall { dst, .. }
        | SsaInst::Copy { dst, .. }
        | SsaInst::BoxInt { dst, .. }
        | SsaInst::BoxF64 { dst, .. }
        | SsaInst::UnboxInt { dst, .. }
        | SsaInst::UnboxF64 { dst, .. }
        | SsaInst::DecodeBits { dst, .. }
        | SsaInst::ConstTaggedInt { dst, .. }
        | SsaInst::TagImm63 { dst, .. }
        | SsaInst::UntagImm63 { dst, .. }
        | SsaInst::SimdSplat { dst, .. }
        | SsaInst::SimdIota { dst, .. }
        | SsaInst::SimdLoad { dst, .. }
        | SsaInst::SimdBinOp { dst, .. }
        | SsaInst::SimdReduce { dst, .. }
        | SsaInst::SimdExtractLane { dst, .. }
        | SsaInst::ExcCheck { dst }
        | SsaInst::ExcTake { dst } => Some(dst),
        SsaInst::Dup { .. }
        | SsaInst::Drop { .. }
        | SsaInst::StoreField { .. }
        | SsaInst::MakeImmortal { .. }
        | SsaInst::MakeCyclic { .. }
        | SsaInst::SimdStore { .. }
        | SsaInst::ExcThrow { .. }
        | SsaInst::Safepoint => None,
        SsaInst::ThunkYield { dst, .. } => Some(dst),
    }
}

/// For each block, the registers that may hold the tagged zero returned by a call that threw.
/// Their declared type may still be `HeapPtr` (root ADR 0218). A result is dropped in the block
/// entered when the call threw, or, if it is unused, between the call and its `ExcCheck`.
#[must_use]
pub fn results_of_unwound_calls(func: &SsaFunc) -> BTreeMap<BlockId, BTreeSet<VReg>> {
    let mut out: BTreeMap<BlockId, BTreeSet<VReg>> = BTreeMap::new();
    for bb in &func.blocks {
        if let SsaTerm::CondBr {
            cond, then_target, ..
        } = &bb.term
            && let Some(at) = bb
                .insts
                .iter()
                .rposition(|i| matches!(i, SsaInst::ExcCheck { dst } if dst == cond))
        {
            out.entry(*then_target)
                .or_default()
                .extend(bb.insts[..at].iter().filter_map(inst_dst));
            if let Some(dst) = bb.insts[..at]
                .iter()
                .rfind(|i| !matches!(i, SsaInst::Dup { .. } | SsaInst::Drop { .. }))
                .and_then(inst_dst)
            {
                out.entry(bb.id).or_default().insert(dst);
            }
        }
    }
    out
}

pub(super) fn inst_dst(inst: &SsaInst) -> Option<VReg> {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. }
        | SsaInst::CafRef { dst, .. }
        | SsaInst::HostOpaqueLit { dst, .. }
        | SsaInst::BigIntLit { dst, .. }
        | SsaInst::ConstFloat { dst, .. }
        | SsaInst::TriOp { dst, .. }
        | SsaInst::BytesCopy { dst, .. }
        | SsaInst::BytesFill { dst, .. }
        | SsaInst::BinOp { dst, .. }
        | SsaInst::UnOp { dst, .. }
        | SsaInst::Select { dst, .. }
        | SsaInst::AllocCon { dst, .. }
        | SsaInst::DropReuse { dst_token: dst, .. }
        | SsaInst::AllocReuse { dst, .. }
        | SsaInst::LoadTag { dst, .. }
        | SsaInst::LoadField { dst, .. }
        | SsaInst::Call { dst, .. }
        | SsaInst::MakeClosure { dst, .. }
        | SsaInst::MakeBounceClosure { dst, .. }
        | SsaInst::AllocThunk { dst, .. }
        | SsaInst::Force { dst, .. }
        | SsaInst::ClosureFlags { dst, .. }
        | SsaInst::ApplyClosure { dst, .. }
        | SsaInst::ApplyClosureStep { dst, .. }
        | SsaInst::ApplyBounce { dst, .. }
        | SsaInst::Builtin { dst, .. }
        | SsaInst::HostCall { dst, .. }
        | SsaInst::Copy { dst, .. }
        | SsaInst::BoxInt { dst, .. }
        | SsaInst::BoxF64 { dst, .. }
        | SsaInst::UnboxInt { dst, .. }
        | SsaInst::UnboxF64 { dst, .. }
        | SsaInst::DecodeBits { dst, .. }
        | SsaInst::ConstTaggedInt { dst, .. }
        | SsaInst::TagImm63 { dst, .. }
        | SsaInst::UntagImm63 { dst, .. }
        | SsaInst::SimdSplat { dst, .. }
        | SsaInst::SimdIota { dst, .. }
        | SsaInst::SimdLoad { dst, .. }
        | SsaInst::SimdBinOp { dst, .. }
        | SsaInst::SimdReduce { dst, .. }
        | SsaInst::SimdExtractLane { dst, .. }
        | SsaInst::ExcCheck { dst }
        | SsaInst::ExcTake { dst } => Some(*dst),
        SsaInst::Dup { .. }
        | SsaInst::Drop { .. }
        | SsaInst::StoreField { .. }
        | SsaInst::MakeImmortal { .. }
        | SsaInst::MakeCyclic { .. }
        | SsaInst::SimdStore { .. }
        | SsaInst::ExcThrow { .. }
        | SsaInst::Safepoint => None,
        SsaInst::ThunkYield { dst, .. } => Some(*dst),
    }
}

pub(crate) fn for_each_inst_input<F: FnMut(VReg)>(inst: &SsaInst, mut f: F) {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstStr { .. }
        | SsaInst::CafRef { .. }
        | SsaInst::HostOpaqueLit { .. }
        | SsaInst::BigIntLit { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::ExcCheck { .. }
        | SsaInst::ExcTake { .. }
        | SsaInst::Safepoint => {}
        SsaInst::TriOp {
            arg0, arg1, arg2, ..
        } => {
            f(*arg0);
            f(*arg1);
            f(*arg2);
        }
        SsaInst::BytesCopy {
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
            ..
        } => {
            f(*dst_bytes);
            f(*dst_off);
            f(*src_bytes);
            f(*src_off);
            f(*len);
        }
        SsaInst::BytesFill {
            dst_bytes,
            off,
            len,
            byte_val,
            ..
        } => {
            f(*dst_bytes);
            f(*off);
            f(*len);
            f(*byte_val);
        }
        SsaInst::UnOp { arg, .. }
        | SsaInst::DropReuse { src: arg, .. }
        | SsaInst::Dup { src: arg }
        | SsaInst::Drop { src: arg }
        | SsaInst::LoadTag { src: arg, .. }
        | SsaInst::LoadField { src: arg, .. }
        | SsaInst::ClosureFlags { closure: arg, .. }
        | SsaInst::ApplyBounce { bounce: arg, .. }
        | SsaInst::Force { src: arg, .. }
        | SsaInst::ExcThrow { val: arg }
        | SsaInst::Copy { src: arg, .. }
        | SsaInst::BoxInt { src: arg, .. }
        | SsaInst::BoxF64 { src: arg, .. }
        | SsaInst::UnboxInt { src: arg, .. }
        | SsaInst::UnboxF64 { src: arg, .. }
        | SsaInst::DecodeBits { src: arg, .. }
        | SsaInst::TagImm63 { src: arg, .. }
        | SsaInst::UntagImm63 { src: arg, .. }
        | SsaInst::SimdSplat { scalar: arg, .. }
        | SsaInst::SimdReduce { vec: arg, .. }
        | SsaInst::SimdExtractLane { vec: arg, .. } => f(*arg),
        SsaInst::AllocThunk { captures, .. } => {
            for c in captures {
                f(*c);
            }
        }
        SsaInst::BinOp { lhs, rhs, .. } | SsaInst::SimdBinOp { lhs, rhs, .. } => {
            f(*lhs);
            f(*rhs);
        }
        SsaInst::SimdLoad {
            base_ptr, index, ..
        } => {
            f(*base_ptr);
            f(*index);
        }
        SsaInst::SimdStore {
            base_ptr,
            index,
            val,
            ..
        } => {
            f(*base_ptr);
            f(*index);
            f(*val);
        }
        SsaInst::StoreField { obj, val, .. } => {
            f(*obj);
            f(*val);
        }
        SsaInst::MakeImmortal { obj } | SsaInst::MakeCyclic { obj } => f(*obj),
        SsaInst::ThunkYield {
            thunk_self, child, ..
        } => {
            f(*thunk_self);
            f(*child);
        }
        SsaInst::Select {
            cond,
            then_val,
            else_val,
            ..
        } => {
            f(*cond);
            f(*then_val);
            f(*else_val);
        }
        SsaInst::AllocCon { fields, .. }
        | SsaInst::Call { args: fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::MakeBounceClosure {
            captures: fields, ..
        }
        | SsaInst::Builtin { args: fields, .. }
        | SsaInst::HostCall { args: fields, .. } => {
            for &v in fields {
                f(v);
            }
        }
        SsaInst::AllocReuse { token, fields, .. } => {
            f(*token);
            for &v in fields {
                f(v);
            }
        }
        SsaInst::ApplyClosure { closure, args, .. }
        | SsaInst::ApplyClosureStep { closure, args, .. } => {
            f(*closure);
            for &v in args {
                f(v);
            }
        }
        SsaInst::SimdIota { .. } => {}
    }
}

pub(super) fn rewrite_inst_uses_with<F: FnMut(&mut VReg)>(inst: &mut SsaInst, mut sub: F) {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstStr { .. }
        | SsaInst::CafRef { .. }
        | SsaInst::HostOpaqueLit { .. }
        | SsaInst::BigIntLit { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::ExcCheck { .. }
        | SsaInst::ExcTake { .. }
        | SsaInst::Safepoint => {}
        SsaInst::TriOp {
            arg0, arg1, arg2, ..
        } => {
            sub(arg0);
            sub(arg1);
            sub(arg2);
        }
        SsaInst::BytesCopy {
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
            ..
        } => {
            sub(dst_bytes);
            sub(dst_off);
            sub(src_bytes);
            sub(src_off);
            sub(len);
        }
        SsaInst::BytesFill {
            dst_bytes,
            off,
            len,
            byte_val,
            ..
        } => {
            sub(dst_bytes);
            sub(off);
            sub(len);
            sub(byte_val);
        }
        SsaInst::UnOp { arg, .. }
        | SsaInst::DropReuse { src: arg, .. }
        | SsaInst::Dup { src: arg }
        | SsaInst::Drop { src: arg }
        | SsaInst::LoadTag { src: arg, .. }
        | SsaInst::LoadField { src: arg, .. }
        | SsaInst::ClosureFlags { closure: arg, .. }
        | SsaInst::ApplyBounce { bounce: arg, .. }
        | SsaInst::Force { src: arg, .. }
        | SsaInst::ExcThrow { val: arg }
        | SsaInst::Copy { src: arg, .. }
        | SsaInst::BoxInt { src: arg, .. }
        | SsaInst::BoxF64 { src: arg, .. }
        | SsaInst::UnboxInt { src: arg, .. }
        | SsaInst::UnboxF64 { src: arg, .. }
        | SsaInst::DecodeBits { src: arg, .. }
        | SsaInst::TagImm63 { src: arg, .. }
        | SsaInst::UntagImm63 { src: arg, .. }
        | SsaInst::SimdSplat { scalar: arg, .. }
        | SsaInst::SimdReduce { vec: arg, .. }
        | SsaInst::SimdExtractLane { vec: arg, .. } => sub(arg),
        SsaInst::AllocThunk { captures, .. } => {
            for c in captures.iter_mut() {
                sub(c);
            }
        }
        SsaInst::BinOp { lhs, rhs, .. } | SsaInst::SimdBinOp { lhs, rhs, .. } => {
            sub(lhs);
            sub(rhs);
        }
        SsaInst::SimdLoad {
            base_ptr, index, ..
        } => {
            sub(base_ptr);
            sub(index);
        }
        SsaInst::SimdStore {
            base_ptr,
            index,
            val,
            ..
        } => {
            sub(base_ptr);
            sub(index);
            sub(val);
        }
        SsaInst::StoreField { obj, val, .. } => {
            sub(obj);
            sub(val);
        }
        SsaInst::MakeImmortal { obj } | SsaInst::MakeCyclic { obj } => sub(obj),
        SsaInst::ThunkYield {
            thunk_self, child, ..
        } => {
            sub(thunk_self);
            sub(child);
        }
        SsaInst::Select {
            cond,
            then_val,
            else_val,
            ..
        } => {
            sub(cond);
            sub(then_val);
            sub(else_val);
        }
        SsaInst::AllocCon { fields, .. }
        | SsaInst::Call { args: fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::MakeBounceClosure {
            captures: fields, ..
        }
        | SsaInst::Builtin { args: fields, .. }
        | SsaInst::HostCall { args: fields, .. } => fields.iter_mut().for_each(sub),
        SsaInst::AllocReuse { token, fields, .. } => {
            sub(token);
            fields.iter_mut().for_each(sub);
        }
        SsaInst::ApplyClosure { closure, args, .. }
        | SsaInst::ApplyClosureStep { closure, args, .. } => {
            sub(closure);
            args.iter_mut().for_each(sub);
        }
        SsaInst::SimdIota { .. } => {}
    }
}

pub(super) fn rewrite_inst_uses(inst: &mut SsaInst, map: &BTreeMap<VReg, VReg>) {
    rewrite_inst_uses_with(inst, |r| {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    });
}

pub(super) fn rewrite_term_uses_with<F: FnMut(&mut VReg)>(term: &mut SsaTerm, mut sub: F) {
    match term {
        SsaTerm::Return { val } => sub(val),
        SsaTerm::TailCall { args, .. } | SsaTerm::Br { args, .. } => {
            args.iter_mut().for_each(sub);
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            sub(closure);
            args.iter_mut().for_each(sub);
        }
        SsaTerm::CondBr {
            cond,
            then_args,
            else_args,
            ..
        } => {
            sub(cond);
            then_args.iter_mut().for_each(&mut sub);
            else_args.iter_mut().for_each(sub);
        }
        SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => {}
    }
}

pub(super) fn rewrite_term_uses(term: &mut SsaTerm, map: &BTreeMap<VReg, VReg>) {
    rewrite_term_uses_with(term, |r| {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    });
}

pub fn licm_ssa(func: &mut SsaFunc, stats: &mut OptimizationStats) {
    licm_ssa_impl(func, None, stats);
}

pub(super) fn licm_ssa_impl(
    func: &mut SsaFunc,
    env: Option<&SsaFuncEnv>,
    stats: &mut OptimizationStats,
) {
    if func.blocks.len() < 2 {
        return;
    }
    let SsaTerm::Br {
        target: 1,
        args: entry_args,
    } = func.blocks[0].term.clone()
    else {
        return;
    };
    let hdr_params = func.blocks[1].params.clone();
    if entry_args.len() != hdr_params.len() {
        return;
    }
    let reachable = compute_reachable_blocks(&func.blocks);
    let has_backedge = func
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1));
    if !has_backedge {
        return;
    }

    let mut param_is_inv = vec![true; hdr_params.len()];
    for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
        if !reachable[idx] {
            continue;
        }
        match &bb.term {
            SsaTerm::Br { target: 1, args } => {
                for (i, &p) in hdr_params.iter().enumerate() {
                    if args.get(i).copied() != Some(p) {
                        param_is_inv[i] = false;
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
                if *then_target == 1 {
                    for (i, &p) in hdr_params.iter().enumerate() {
                        if then_args.get(i).copied() != Some(p) {
                            param_is_inv[i] = false;
                        }
                    }
                }
                if *else_target == 1 {
                    for (i, &p) in hdr_params.iter().enumerate() {
                        if else_args.get(i).copied() != Some(p) {
                            param_is_inv[i] = false;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
        }
    }
    let mut subst: BTreeMap<VReg, VReg> = BTreeMap::new();
    for (i, &p) in hdr_params.iter().enumerate() {
        if param_is_inv[i] {
            subst.insert(p, entry_args[i]);
            inv_vregs.insert(entry_args[i]);
        }
    }

    let raw = compute_raw_ints(func, env);
    let mut changed = true;
    while changed {
        changed = false;
        for bb_idx in 1..func.blocks.len() {
            if !reachable[bb_idx] {
                continue;
            }
            let mut hoisted = Vec::new();
            let mut remaining = Vec::with_capacity(func.blocks[bb_idx].insts.len());
            for inst in std::mem::take(&mut func.blocks[bb_idx].insts) {
                let mut all_inv = is_speculatable_inst(&inst, &raw);
                if all_inv {
                    for_each_inst_input(&inst, |r| {
                        if !inv_vregs.contains(subst.get(&r).unwrap_or(&r)) {
                            all_inv = false;
                        }
                    });
                }
                if all_inv {
                    let mut h = inst;
                    rewrite_inst_uses(&mut h, &subst);
                    if let Some(d) = inst_dst(&h) {
                        inv_vregs.insert(d);
                    }
                    hoisted.push(h);
                    stats.licm_hoisted += 1;
                    changed = true;
                } else {
                    remaining.push(inst);
                }
            }
            func.blocks[0].insts.extend(hoisted);
            func.blocks[bb_idx].insts = remaining;
        }
    }
    if !subst.is_empty() {
        for (idx, bb) in func.blocks.iter_mut().enumerate() {
            if !reachable[idx] {
                continue;
            }
            for inst in &mut bb.insts {
                rewrite_inst_uses(inst, &subst);
            }
            rewrite_term_uses(&mut bb.term, &subst);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ExprKey {
    ConstInt(i64),
    ConstBool(bool),
    UnOp(u8, VReg),
    BinOp(u8, VReg, VReg),
    Select(VReg, VReg, VReg),
}

pub(super) const fn prim_code(op: PrimOp) -> u8 {
    match op {
        PrimOp::Add => 1,
        PrimOp::Sub => 2,
        PrimOp::Mul => 3,
        PrimOp::Div => 4,
        PrimOp::Mod => 5,
        PrimOp::Neg => 6,
        PrimOp::Eq => 7,
        PrimOp::Ne => 8,
        PrimOp::Lt => 9,
        PrimOp::Le => 10,
        PrimOp::Gt => 11,
        PrimOp::Ge => 12,
        PrimOp::Append => 13,
        PrimOp::StrEq => 14,
        PrimOp::BitAnd => 15,
        PrimOp::BitOr => 16,
        PrimOp::BitXor => 17,
        PrimOp::BitNot => 18,
        PrimOp::Shl => 19,
        PrimOp::AShr => 20,
        PrimOp::LShr => 21,
        PrimOp::UDiv => 22,
        PrimOp::UMod => 23,
        PrimOp::ULt => 24,
        PrimOp::ULe => 25,
        PrimOp::UGt => 26,
        PrimOp::UGe => 27,
        PrimOp::FAdd => 28,
        PrimOp::FSub => 29,
        PrimOp::FMul => 30,
        PrimOp::FDiv => 31,
        PrimOp::FNeg => 32,
        PrimOp::FSqrt => 33,
        PrimOp::FAbs => 34,
        PrimOp::FEq => 35,
        PrimOp::FNe => 36,
        PrimOp::FLt => 37,
        PrimOp::FLe => 38,
        PrimOp::FGt => 39,
        PrimOp::FGe => 40,
        PrimOp::IntToFloat => 41,
        PrimOp::FloatToInt => 42,
        PrimOp::FRound32 => 43,
        PrimOp::StrLen => 44,
        PrimOp::StrByteAt => 45,
        PrimOp::CharToStr => 46,
        PrimOp::IntToStr => 47,
        PrimOp::StrSlice => 48,
        PrimOp::RefNew => 49,
        PrimOp::RefGet => 50,
        PrimOp::RefSet => 51,
        PrimOp::ArrayNew => 52,
        PrimOp::ArrayLen => 53,
        PrimOp::ArrayGet => 54,
        PrimOp::ArraySet => 55,
        PrimOp::BytesNew => 56,
        PrimOp::BytesLen => 57,
        PrimOp::BytesGet => 58,
        PrimOp::BytesSet => 59,
        PrimOp::ExactIsSmall => 60,
        PrimOp::ExactSmallVal => 61,
        PrimOp::ExactFromSmall => 62,
        PrimOp::BytesCopy => 63,
        PrimOp::BytesGetU32 => 64,
        PrimOp::BytesSetU32 => 65,
        PrimOp::BytesFill => 66,
        PrimOp::UMulHi => 67,
        PrimOp::ExactLen => 68,
        PrimOp::ExactNeg => 69,
        PrimOp::ExactWord => 70,
        PrimOp::ExactNew => 71,
        PrimOp::ExactSetWord => 72,
        PrimOp::ExactFinish => 73,
        PrimOp::ExactToStr => 74,
        PrimOp::ExactIsNull => 75,
        PrimOp::ExactFailed => 76,
        PrimOp::FloatToBits => 77,
        PrimOp::BitsToFloat => 78,
        PrimOp::ArrayUnshare => 79,
        PrimOp::ClosureArity => 80,
    }
}

#[derive(Clone, Copy)]
pub(super) enum PuritySource<'a> {
    Map(&'a BTreeMap<String, Purity>),
    Env(&'a SsaFuncEnv),
}

impl PuritySource<'_> {
    #[inline]
    fn is_total_pure(self, name: &str) -> bool {
        match self {
            Self::Map(m) => m.get(name) == Some(&Purity::TotalPure),
            Self::Env(e) => e.purity(name) == Some(Purity::TotalPure),
        }
    }

    fn can_share_result(self, name: &str) -> bool {
        match self {
            Self::Map(_) => true,
            Self::Env(e) => e.can_share_result(name),
        }
    }
}

#[inline]
pub(super) fn resolve_reg_vec(replacements: &[VReg], mut r: VReg) -> VReg {
    let mut steps = 0;
    while r < replacements.len() {
        let next = replacements[r];
        if next == usize::MAX || next == r || steps > replacements.len() {
            break;
        }
        r = next;
        steps += 1;
    }
    r
}

#[inline]
pub(super) fn record_rep(replacements: &mut Vec<VReg>, has_rep: &mut bool, dst: VReg, val: VReg) {
    if dst >= replacements.len() {
        replacements.resize(dst + 1, usize::MAX);
    }
    replacements[dst] = val;
    *has_rep = true;
}

/// The integer kinds of the results that CSE can share. A kind tells only what is checked later, so
/// two operations that differ only in whether their kind is known still become one.
#[derive(Default)]
struct IntKinds {
    known: BTreeMap<VReg, IntKind>,
    changed: BTreeSet<VReg>,
}

impl IntKinds {
    fn define(&mut self, dst: VReg, kind: IntKind) {
        if kind != IntKind::Unresolved {
            self.known.insert(dst, kind);
        }
    }

    /// Lets the operation that defines `existing` also stand for one of kind `kind`, unless the
    /// kinds are in conflict.
    fn join(&mut self, existing: VReg, kind: IntKind) -> bool {
        let old = self.known.get(&existing).copied().unwrap_or_default();
        let Some(new) = old.join(kind) else {
            return false;
        };
        if new != old {
            self.known.insert(existing, new);
            self.changed.insert(existing);
        }
        true
    }

    fn write_back(&self, func: &mut SsaFunc) {
        if self.changed.is_empty() {
            return;
        }
        for inst in func.blocks.iter_mut().flat_map(|bb| &mut bb.insts) {
            if let SsaInst::BinOp { dst, kind, .. } | SsaInst::UnOp { dst, kind, .. } = inst
                && self.changed.contains(dst)
            {
                *kind = self.known[dst];
            }
        }
    }
}

pub fn cse_ssa(
    func: &mut SsaFunc,
    func_purities: &BTreeMap<String, Purity>,
    stats: &mut OptimizationStats,
) {
    cse_ssa_impl(func, PuritySource::Map(func_purities), stats);
}

pub(super) fn cse_ssa_impl(
    func: &mut SsaFunc,
    func_purities: PuritySource<'_>,
    stats: &mut OptimizationStats,
) {
    let reachable = compute_reachable_blocks(&func.blocks);
    let num_vregs = func.num_vregs;
    let multi_block = func.blocks.len() > 1;
    let mut global_map: BTreeMap<ExprKey, VReg> = BTreeMap::new();
    let mut global_consts: Vec<Option<i64>> = Vec::new();
    let mut global_bools: Vec<Option<bool>> = Vec::new();
    let mut replacements: Vec<VReg> = vec![usize::MAX; num_vregs];
    let mut has_replacements = false;
    let mut kinds = IntKinds::default();

    for bb_idx in 0..func.blocks.len() {
        if !reachable[bb_idx] {
            continue;
        }
        let mut local_map = if bb_idx == 0 {
            BTreeMap::new()
        } else {
            global_map.clone()
        };
        let mut local_consts = if bb_idx == 0 {
            vec![None; num_vregs]
        } else {
            global_consts.clone()
        };
        let mut local_bools = if bb_idx == 0 {
            vec![None; num_vregs]
        } else {
            global_bools.clone()
        };
        let mut new_insts = Vec::with_capacity(func.blocks[bb_idx].insts.len());
        let mut local_calls: BTreeMap<(String, Vec<VReg>), VReg> = BTreeMap::new();

        for mut inst in std::mem::take(&mut func.blocks[bb_idx].insts) {
            if has_replacements {
                rewrite_inst_uses_with(&mut inst, |r| {
                    if *r < replacements.len() && replacements[*r] != usize::MAX {
                        *r = replacements[*r];
                    }
                });
            }
            match &inst {
                SsaInst::Copy { dst, src } => {
                    let root = resolve_reg_vec(&replacements, *src);
                    record_rep(&mut replacements, &mut has_replacements, *dst, root);
                    stats.cse_eliminated += 1;
                    continue;
                }
                SsaInst::ConstInt { dst, val } => {
                    let key = ExprKey::ConstInt(*val);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                    if *dst >= local_consts.len() {
                        local_consts.resize(*dst + 1, None);
                    }
                    local_consts[*dst] = Some(*val);
                }
                SsaInst::ConstBool { dst, val } => {
                    let key = ExprKey::ConstBool(*val);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                    if *dst >= local_bools.len() {
                        local_bools.resize(*dst + 1, None);
                    }
                    local_bools[*dst] = Some(*val);
                }
                SsaInst::BinOp {
                    dst,
                    op,
                    kind,
                    lhs,
                    rhs,
                } if is_reusable_inst(&inst)
                    || matches!(
                        op,
                        PrimOp::BitAnd
                            | PrimOp::BitOr
                            | PrimOp::BitXor
                            | PrimOp::Shl
                            | PrimOp::AShr
                            | PrimOp::LShr
                            | PrimOp::ULt
                            | PrimOp::ULe
                            | PrimOp::UGt
                            | PrimOp::UGe
                            | PrimOp::Div
                            | PrimOp::Mod
                            | PrimOp::UDiv
                            | PrimOp::UMod
                    ) =>
                {
                    let involves_small_int = func.vreg_types.get(*lhs).copied()
                        == Some(ValType::SmallInt)
                        || func.vreg_types.get(*rhs).copied() == Some(ValType::SmallInt)
                        || func.vreg_types.get(*dst).copied() == Some(ValType::SmallInt);
                    // An exact operation on known 64-bit integers has the wrong mark, which
                    // `expand_exact_ops` reports: it must not be folded away here.
                    if !involves_small_int
                        && *kind != IntKind::Exact
                        && let (Some(cl), Some(cr)) = (
                            local_consts.get(*lhs).copied().flatten(),
                            local_consts.get(*rhs).copied().flatten(),
                        )
                    {
                        if let Some(bval) = eval_const_int_cmp(*op, cl, cr) {
                            stats.cse_eliminated += 1;
                            let key = ExprKey::ConstBool(bval);
                            if let Some(&existing) = local_map.get(&key) {
                                record_rep(
                                    &mut replacements,
                                    &mut has_replacements,
                                    *dst,
                                    existing,
                                );
                                continue;
                            }
                            local_map.insert(key, *dst);
                            if *dst >= local_bools.len() {
                                local_bools.resize(*dst + 1, None);
                            }
                            local_bools[*dst] = Some(bval);
                            new_insts.push(SsaInst::ConstBool {
                                dst: *dst,
                                val: bval,
                            });
                            continue;
                        }
                        if let Some(fv) = eval_const_int_arith(*op, cl, cr) {
                            stats.cse_eliminated += 1;
                            let key = ExprKey::ConstInt(fv);
                            if let Some(&existing) = local_map.get(&key) {
                                record_rep(
                                    &mut replacements,
                                    &mut has_replacements,
                                    *dst,
                                    existing,
                                );
                                continue;
                            }
                            local_map.insert(key, *dst);
                            if *dst >= local_consts.len() {
                                local_consts.resize(*dst + 1, None);
                            }
                            local_consts[*dst] = Some(fv);
                            new_insts.push(SsaInst::ConstInt { dst: *dst, val: fv });
                            continue;
                        }
                    }
                    if is_reusable_inst(&inst) {
                        let (mut l, mut r) = (*lhs, *rhs);
                        if matches!(
                            op,
                            PrimOp::Add
                                | PrimOp::Mul
                                | PrimOp::Eq
                                | PrimOp::Ne
                                | PrimOp::BitAnd
                                | PrimOp::BitOr
                                | PrimOp::BitXor
                        ) && l > r
                        {
                            std::mem::swap(&mut l, &mut r);
                        }
                        let key = ExprKey::BinOp(prim_code(*op), l, r);
                        if let Some(&existing) = local_map.get(&key) {
                            if !kinds.join(existing, *kind) {
                                new_insts.push(inst);
                                continue;
                            }
                            record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                            stats.cse_eliminated += 1;
                            continue;
                        }
                        local_map.insert(key, *dst);
                        kinds.define(*dst, *kind);
                    }
                }
                SsaInst::UnOp { dst, op, kind, arg }
                    if matches!(op, PrimOp::Neg | PrimOp::BitNot) =>
                {
                    let involves_small_int = func.vreg_types.get(*arg).copied()
                        == Some(ValType::SmallInt)
                        || func.vreg_types.get(*dst).copied() == Some(ValType::SmallInt);
                    if !involves_small_int
                        && *kind != IntKind::Exact
                        && let Some(c) = local_consts.get(*arg).copied().flatten()
                    {
                        let fv = match op {
                            PrimOp::Neg => c.wrapping_neg(),
                            PrimOp::BitNot => !c,
                            _ => unreachable!(),
                        };
                        stats.cse_eliminated += 1;
                        let key = ExprKey::ConstInt(fv);
                        if let Some(&existing) = local_map.get(&key) {
                            record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                            continue;
                        }
                        local_map.insert(key, *dst);
                        if *dst >= local_consts.len() {
                            local_consts.resize(*dst + 1, None);
                        }
                        local_consts[*dst] = Some(fv);
                        new_insts.push(SsaInst::ConstInt { dst: *dst, val: fv });
                        continue;
                    }
                    let key = ExprKey::UnOp(prim_code(*op), *arg);
                    if let Some(&existing) = local_map.get(&key) {
                        if !kinds.join(existing, *kind) {
                            new_insts.push(inst);
                            continue;
                        }
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                    kinds.define(*dst, *kind);
                }
                SsaInst::Select {
                    dst,
                    cond,
                    then_val,
                    else_val,
                } => {
                    if let Some(b) = local_bools.get(*cond).copied().flatten() {
                        let chosen = if b { *then_val } else { *else_val };
                        let root = resolve_reg_vec(&replacements, chosen);
                        record_rep(&mut replacements, &mut has_replacements, *dst, root);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    if then_val == else_val {
                        let root = resolve_reg_vec(&replacements, *then_val);
                        record_rep(&mut replacements, &mut has_replacements, *dst, root);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    let key = ExprKey::Select(*cond, *then_val, *else_val);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::Call {
                    dst,
                    func: callee,
                    args,
                } if func_purities.is_total_pure(callee)
                    && func_purities.can_share_result(callee) =>
                {
                    // `insert_perceus_rc` adds the `Dup` for the second use (ADR 0177).
                    let key = (callee.clone(), args.clone());
                    if let Some(&existing) = local_calls.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_calls.insert(key, *dst);
                }
                _ => {}
            }
            new_insts.push(inst);
        }
        func.blocks[bb_idx].insts = new_insts;
        if has_replacements {
            rewrite_term_uses_with(&mut func.blocks[bb_idx].term, |r| {
                if *r < replacements.len() && replacements[*r] != usize::MAX {
                    *r = replacements[*r];
                }
            });
        }
        if bb_idx == 0 && multi_block {
            global_map = local_map;
            global_consts = local_consts;
            global_bools = local_bools;
        }
    }
    kinds.write_back(func);
    if has_replacements {
        let mut resolved = vec![usize::MAX; replacements.len()];
        for (k, &v) in replacements.iter().enumerate() {
            if v != usize::MAX {
                resolved[k] = resolve_reg_vec(&replacements, k);
            }
        }
        for (idx, bb) in func.blocks.iter_mut().enumerate() {
            if !reachable[idx] {
                continue;
            }
            for inst in &mut bb.insts {
                rewrite_inst_uses_with(inst, |r| {
                    if *r < resolved.len() && resolved[*r] != usize::MAX {
                        *r = resolved[*r];
                    }
                });
            }
            rewrite_term_uses_with(&mut bb.term, |r| {
                if *r < resolved.len() && resolved[*r] != usize::MAX {
                    *r = resolved[*r];
                }
            });
        }
    }
}

pub(super) const fn eval_const_int_cmp(op: PrimOp, cl: i64, cr: i64) -> Option<bool> {
    match op {
        PrimOp::Eq => Some(cl == cr),
        PrimOp::Ne => Some(cl != cr),
        PrimOp::Lt => Some(cl < cr),
        PrimOp::Le => Some(cl <= cr),
        PrimOp::Gt => Some(cl > cr),
        PrimOp::Ge => Some(cl >= cr),
        PrimOp::ULt => Some((cl as u64) < (cr as u64)),
        PrimOp::ULe => Some((cl as u64) <= (cr as u64)),
        PrimOp::UGt => Some((cl as u64) > (cr as u64)),
        PrimOp::UGe => Some((cl as u64) >= (cr as u64)),
        _ => None,
    }
}

pub(super) const fn eval_const_int_arith(op: PrimOp, cl: i64, cr: i64) -> Option<i64> {
    match op {
        PrimOp::Add => Some(cl.wrapping_add(cr)),
        PrimOp::Sub => Some(cl.wrapping_sub(cr)),
        PrimOp::Mul => Some(cl.wrapping_mul(cr)),
        PrimOp::BitAnd => Some(cl & cr),
        PrimOp::BitOr => Some(cl | cr),
        PrimOp::BitXor => Some(cl ^ cr),
        PrimOp::Shl => Some(cl.wrapping_shl((cr as u32) & 63)),
        PrimOp::AShr => Some(cl.wrapping_shr((cr as u32) & 63)),
        PrimOp::LShr => Some(((cl as u64).wrapping_shr((cr as u32) & 63)) as i64),
        // Zero divisors and `MIN / -1` follow the table of root ADR 0170.
        PrimOp::Div if cr == 0 => Some(0),
        PrimOp::Div => Some(cl.wrapping_div(cr)),
        PrimOp::Mod if cr == 0 => Some(cl),
        PrimOp::Mod => Some(cl.wrapping_rem(cr)),
        PrimOp::UDiv | PrimOp::UMod if cr == 0 => Some(0),
        PrimOp::UDiv => Some(((cl as u64) / (cr as u64)) as i64),
        PrimOp::UMod => Some(((cl as u64) % (cr as u64)) as i64),
        _ => None,
    }
}

pub(super) fn term_inputs(term: &SsaTerm) -> Vec<VReg> {
    match term {
        SsaTerm::Return { val } => vec![*val],
        SsaTerm::TailCall { args, .. } | SsaTerm::Br { args, .. } => args.clone(),
        SsaTerm::TailApplyClosure { closure, args } => {
            let mut u = Vec::with_capacity(1 + args.len());
            u.push(*closure);
            u.extend_from_slice(args);
            u
        }
        SsaTerm::CondBr {
            cond,
            then_args,
            else_args,
            ..
        } => {
            let mut u = Vec::with_capacity(1 + then_args.len() + else_args.len());
            u.push(*cond);
            u.extend_from_slice(then_args);
            u.extend_from_slice(else_args);
            u
        }
        SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => Vec::new(),
    }
}

pub(super) const fn is_pure_dce_inst(inst: &SsaInst) -> bool {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::Copy { .. }
        | SsaInst::BoxInt { .. }
        | SsaInst::BoxF64 { .. }
        | SsaInst::UnboxInt { .. }
        | SsaInst::UnboxF64 { .. }
        | SsaInst::DecodeBits { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::TagImm63 { .. }
        | SsaInst::UntagImm63 { .. }
        | SsaInst::SimdSplat { .. }
        | SsaInst::SimdIota { .. }
        | SsaInst::SimdLoad { .. }
        | SsaInst::SimdBinOp { .. }
        | SsaInst::SimdReduce { .. }
        | SsaInst::SimdExtractLane { .. }
        | SsaInst::Select { .. }
        | SsaInst::LoadTag { .. }
        | SsaInst::LoadField { .. }
        | SsaInst::ClosureFlags { .. } => true,
        SsaInst::UnOp { op, .. } => matches!(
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
                | PrimOp::ClosureArity
                | PrimOp::StrLen
        ),
        SsaInst::BinOp { op, .. } => matches!(
            op,
            PrimOp::Add
                | PrimOp::Sub
                | PrimOp::Mul
                | PrimOp::Eq
                | PrimOp::Ne
                | PrimOp::Lt
                | PrimOp::Le
                | PrimOp::Gt
                | PrimOp::Ge
                | PrimOp::BitAnd
                | PrimOp::BitOr
                | PrimOp::BitXor
                | PrimOp::Shl
                | PrimOp::AShr
                | PrimOp::LShr
                | PrimOp::ULt
                | PrimOp::ULe
                | PrimOp::UGt
                | PrimOp::UGe
                | PrimOp::FAdd
                | PrimOp::FSub
                | PrimOp::FMul
                | PrimOp::FDiv
                | PrimOp::FEq
                | PrimOp::FNe
                | PrimOp::FLt
                | PrimOp::FLe
                | PrimOp::FGt
                | PrimOp::FGe
                | PrimOp::StrEq
        ),
        _ => false,
    }
}

/// Iteratively eliminates pure SSA instructions whose destination registers have zero uses.
pub fn dce_ssa(func: &mut SsaFunc) -> bool {
    let n = func.num_vregs;
    if n == 0 {
        return false;
    }
    let mut any_changed = false;
    loop {
        let uses = dce::use_counts(func);
        let mut changed = false;
        for bb in &mut func.blocks {
            let before = bb.insts.len();
            bb.insts.retain(|inst| {
                !(is_pure_dce_inst(inst) && inst_dst(inst).is_some_and(|d| d < n && uses[d] == 0))
            });
            if bb.insts.len() != before {
                changed = true;
            }
        }
        if !changed {
            break;
        }
        any_changed = true;
    }
    any_changed
}

pub(super) fn prune_loop_block_args(func: &mut SsaFunc) -> bool {
    let mut any_changed = false;
    let reachable = compute_reachable_blocks(&func.blocks);

    // 1. Self-tail loop header invariant parameter elimination (`bb0 -> bb1`).
    if func.blocks.len() >= 2
        && let SsaTerm::Br {
            target: 1,
            args: entry_args,
        } = func.blocks[0].term.clone()
        && !func.blocks[1].params.is_empty()
        && entry_args.len() == func.blocks[1].params.len()
        && func
            .blocks
            .iter()
            .enumerate()
            .skip(1)
            .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1))
    {
        let hdr_params = func.blocks[1].params.clone();
        let mut defined_outside: BTreeSet<VReg> = func.params.iter().copied().collect();
        defined_outside.extend(func.blocks[0].params.iter().copied());
        for inst in &func.blocks[0].insts {
            if let Some(d) = inst_dst(inst) {
                defined_outside.insert(d);
            }
        }
        let mut defined_inside: BTreeSet<VReg> = BTreeSet::new();
        for bb in func.blocks.iter().skip(1) {
            defined_inside.extend(bb.params.iter().copied());
            for inst in &bb.insts {
                if let Some(d) = inst_dst(inst) {
                    defined_inside.insert(d);
                }
            }
        }

        let mut param_is_inv: Vec<bool> = entry_args
            .iter()
            .map(|ea| defined_outside.contains(ea) && !defined_inside.contains(ea))
            .collect();

        for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
            if !reachable[idx] {
                continue;
            }
            let check_edge = |args: &[VReg], flags: &mut [bool]| {
                for (i, &p) in hdr_params.iter().enumerate() {
                    let arg = args.get(i).copied();
                    if arg != Some(p) && arg != Some(entry_args[i]) {
                        flags[i] = false;
                    }
                }
            };
            match &bb.term {
                SsaTerm::Br { target: 1, args } => check_edge(args, &mut param_is_inv),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    if *then_target == 1 {
                        check_edge(then_args, &mut param_is_inv);
                    }
                    if *else_target == 1 {
                        check_edge(else_args, &mut param_is_inv);
                    }
                }
                _ => {}
            }
        }

        let mut subst: BTreeMap<VReg, VReg> = BTreeMap::new();
        for (i, &p) in hdr_params.iter().enumerate() {
            if param_is_inv[i] && p != entry_args[i] {
                subst.insert(p, entry_args[i]);
            }
        }
        if !subst.is_empty() {
            for bb in &mut func.blocks {
                for inst in &mut bb.insts {
                    rewrite_inst_uses(inst, &subst);
                }
                rewrite_term_uses(&mut bb.term, &subst);
            }
        }
        if param_is_inv.iter().any(|&f| f) {
            let keep: Vec<bool> = param_is_inv.iter().map(|&inv| !inv).collect();
            remove_block_params_by_mask(func, 1, &keep);
            any_changed = true;
        }
    }

    // 2. Unused block parameter elimination for any block `bb_id >= 1` whose params are never read.
    for bb_id in 1..func.blocks.len() {
        let params = func.blocks[bb_id].params.clone();
        if params.is_empty() {
            continue;
        }
        let mut used = vec![false; func.num_vregs];
        for bb in &func.blocks {
            for inst in &bb.insts {
                for_each_inst_input(inst, |u| {
                    if u < used.len() {
                        used[u] = true;
                    }
                });
            }
            let mark_edge = |target: BlockId, args: &[VReg], used: &mut [bool]| {
                for (i, &a) in args.iter().enumerate() {
                    let is_self_passthrough = target == bb_id && params.get(i).copied() == Some(a);
                    if !is_self_passthrough && a < used.len() {
                        used[a] = true;
                    }
                }
            };
            match &bb.term {
                SsaTerm::Return { val } => {
                    if *val < used.len() {
                        used[*val] = true;
                    }
                }
                SsaTerm::TailCall { args, .. } => {
                    for &a in args {
                        if a < used.len() {
                            used[a] = true;
                        }
                    }
                }
                SsaTerm::TailApplyClosure { closure, args } => {
                    if *closure < used.len() {
                        used[*closure] = true;
                    }
                    for &a in args {
                        if a < used.len() {
                            used[a] = true;
                        }
                    }
                }
                SsaTerm::Br { target, args } => mark_edge(*target, args, &mut used),
                SsaTerm::CondBr {
                    cond,
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                } => {
                    if *cond < used.len() {
                        used[*cond] = true;
                    }
                    mark_edge(*then_target, then_args, &mut used);
                    mark_edge(*else_target, else_args, &mut used);
                }
                SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => {}
            }
        }
        let keep: Vec<bool> = params.iter().map(|&p| p < used.len() && used[p]).collect();
        if keep.iter().any(|&k| !k) {
            remove_block_params_by_mask(func, bb_id, &keep);
            any_changed = true;
        }
    }

    any_changed
}

pub(super) fn remove_block_params_by_mask(func: &mut SsaFunc, target_bb: BlockId, keep: &[bool]) {
    let orig_len = keep.len();
    let filter_vec = |vec: &mut Vec<VReg>| {
        if vec.len() == orig_len {
            let mut idx = 0usize;
            vec.retain(|_| {
                let k = keep[idx];
                idx += 1;
                k
            });
        }
    };
    filter_vec(&mut func.blocks[target_bb].params);
    for bb in &mut func.blocks {
        match &mut bb.term {
            SsaTerm::Br { target, args } if *target == target_bb => filter_vec(args),
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                if *then_target == target_bb {
                    filter_vec(then_args);
                }
                if *else_target == target_bb {
                    filter_vec(else_args);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn compact_vregs(func: &mut SsaFunc, ctor_fields: &mut BTreeMap<VReg, Vec<ValType>>) {
    let live = collect_live_vregs(func);
    if live.iter().all(|&b| b) {
        return;
    }
    let mut map: BTreeMap<VReg, VReg> = BTreeMap::new();
    let mut new_types = Vec::new();
    let mut next_id = 0usize;
    for (v, &is_live) in live.iter().enumerate() {
        if is_live {
            map.insert(v, next_id);
            new_types.push(func.vreg_types.get(v).copied().unwrap_or(ValType::Unknown));
            next_id += 1;
        }
    }
    for r in &mut func.params {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    }
    for bb in &mut func.blocks {
        for r in &mut bb.params {
            if let Some(&nr) = map.get(r) {
                *r = nr;
            }
        }
        for inst in &mut bb.insts {
            if let Some(d) = inst_dst_mut(inst)
                && let Some(&nr) = map.get(d)
            {
                *d = nr;
            }
            rewrite_inst_uses(inst, &map);
        }
        rewrite_term_uses(&mut bb.term, &map);
    }
    func.num_vregs = next_id;
    func.vreg_types = new_types;
    let old_cf = std::mem::take(ctor_fields);
    for (v, fts) in old_cf {
        if let Some(&nv) = map.get(&v) {
            ctor_fields.insert(nv, fts);
        }
    }
}

pub(super) fn prune_loop_block_args_and_dce(
    func: &mut SsaFunc,
    ctor_fields: &mut BTreeMap<VReg, Vec<ValType>>,
    worklist_dce: bool,
) {
    loop {
        let mut changed = if worklist_dce {
            dce::eliminate_with_worklist(func)
        } else {
            dce_ssa(func)
        };
        changed |= prune_loop_block_args(func);
        if !changed {
            break;
        }
    }
    compact_vregs(func, ctor_fields);
}

pub(super) fn alloc_scalar_vreg(func: &mut SsaFunc) -> VReg {
    let r = func.num_vregs;
    func.num_vregs += 1;
    if func.vreg_types.len() < func.num_vregs {
        func.vreg_types.resize(func.num_vregs, ValType::Scalar);
    } else {
        func.vreg_types[r] = ValType::Scalar;
    }
    r
}

#[derive(Clone, Copy)]
pub(super) enum SmallIntSource<'a> {
    Set(&'a BTreeSet<String>),
    Env(&'a SsaFuncEnv),
}

impl SmallIntSource<'_> {
    #[inline]
    fn contains(self, name: &str) -> bool {
        match self {
            Self::Set(s) => s.contains(name),
            Self::Env(e) => e.is_small_int(name),
        }
    }
}

pub(super) fn compute_small_int_taint(
    func: &SsaFunc,
    small_int_funcs: SmallIntSource<'_>,
) -> Vec<bool> {
    let n = func.num_vregs;
    let mut tainted = vec![false; n];
    for (r, &ty) in func.vreg_types.iter().enumerate() {
        if r < n && ty == ValType::SmallInt {
            tainted[r] = true;
        }
    }
    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                SsaInst::BigIntLit { dst, .. } if *dst < n => tainted[*dst] = true,
                SsaInst::Call {
                    dst, func: callee, ..
                } if *dst < n && small_int_funcs.contains(callee) => {
                    tainted[*dst] = true;
                }
                _ => {}
            }
        }
    }
    loop {
        let mut changed = false;
        let mark = |t: &mut [bool], r: VReg, ch: &mut bool| {
            if r < t.len() && !t[r] {
                t[r] = true;
                *ch = true;
            }
        };
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::BinOp {
                        dst,
                        op: PrimOp::Add | PrimOp::Sub | PrimOp::Mul,
                        lhs,
                        rhs,
                        ..
                    } if (*lhs < n && tainted[*lhs])
                        || (*rhs < n && tainted[*rhs])
                        || (*dst < n && tainted[*dst]) =>
                    {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    SsaInst::UnOp {
                        dst,
                        op: PrimOp::Neg,
                        arg,
                        ..
                    } if *arg < n && tainted[*arg] => {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    SsaInst::Copy { dst, src } if *src < n && tainted[*src] => {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if (*then_val < n && tainted[*then_val])
                        || (*else_val < n && tainted[*else_val]) =>
                    {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    _ => {}
                }
            }
            let mut propagate_edge = |target: BlockId, args: &[VReg]| {
                if let Some(tbb) = func.blocks.get(target) {
                    for (&p, &a) in tbb.params.iter().zip(args.iter()) {
                        if a < n && tainted[a] {
                            mark(&mut tainted, p, &mut changed);
                        }
                    }
                }
            };
            match &bb.term {
                SsaTerm::Br { target, args } => propagate_edge(*target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    propagate_edge(*then_target, then_args);
                    propagate_edge(*else_target, else_args);
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
    tainted
}

/// Reassociates 64-bit wrapping integer `Add`/`Sub` chains, folding constants, canceling
/// opposite-sign terms, and hoisting combined loop-invariant subexpressions out of loops.
/// Excludes `ValType::SmallInt` and `Float64` (`FAdd`/`FSub`).
pub fn reassociate_int_ops(
    func: &mut SsaFunc,
    small_int_funcs: &BTreeSet<String>,
    stats: &mut OptimizationStats,
) {
    reassociate_int_ops_impl(func, SmallIntSource::Set(small_int_funcs), stats);
}

pub(super) fn reassociate_int_ops_impl(
    func: &mut SsaFunc,
    small_int_funcs: SmallIntSource<'_>,
    stats: &mut OptimizationStats,
) {
    let n = func.num_vregs;
    if n == 0 || func.blocks.is_empty() {
        return;
    }
    let tainted_small_int = compute_small_int_taint(func, small_int_funcs);
    let non_wrapping: Vec<bool> = (0..n)
        .map(|r| {
            tainted_small_int.get(r).copied() == Some(true)
                || func.vreg_types.get(r).copied() == Some(ValType::Float64)
        })
        .collect();
    let is_safe_add_sub = |inst: &SsaInst| -> Option<(VReg, PrimOp, IntKind, VReg, VReg)> {
        if let SsaInst::BinOp {
            dst,
            op: op @ (PrimOp::Add | PrimOp::Sub),
            kind: kind @ (IntKind::Wrap64 | IntKind::Unresolved),
            lhs,
            rhs,
        } = inst
        {
            let is_bad = |r: VReg| non_wrapping.get(r).copied() == Some(true);
            if !is_bad(*dst) && !is_bad(*lhs) && !is_bad(*rhs) {
                return Some((*dst, *op, *kind, *lhs, *rhs));
            }
        }
        None
    };

    let reachable = compute_reachable_blocks(&func.blocks);
    let mut def_counts = vec![0usize; n];
    let mut use_counts = vec![0usize; n];
    for &p in &func.params {
        if p < n {
            def_counts[p] += 1;
        }
    }
    for bb in &func.blocks {
        for &p in &bb.params {
            if p < n {
                def_counts[p] += 1;
            }
        }
        for inst in &bb.insts {
            if let Some(d) = inst_dst(inst)
                && d < n
            {
                def_counts[d] += 1;
            }
            for_each_inst_input(inst, |u| {
                if u < n {
                    use_counts[u] += 1;
                }
            });
        }
        for u in term_inputs(&bb.term) {
            if u < n {
                use_counts[u] += 1;
            }
        }
    }

    let is_loop_with_preheader = func.blocks.len() >= 2
        && matches!(func.blocks[0].term, SsaTerm::Br { target: 1, .. })
        && func
            .blocks
            .iter()
            .enumerate()
            .skip(1)
            .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1));

    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    let mut bb0_consts: BTreeMap<VReg, i64> = BTreeMap::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
            if let SsaInst::ConstInt { dst, val } = inst
                && def_counts.get(*dst).copied() == Some(1)
            {
                bb0_consts.insert(*dst, *val);
            }
        }
    }

    let mut hoisted_to_bb0: Vec<SsaInst> = Vec::new();
    let bb_count = func.blocks.len();
    for bb_idx in 0..bb_count {
        if !reachable[bb_idx] {
            continue;
        }
        let insts_snapshot = func.blocks[bb_idx].insts.clone();
        let mut local_defs: BTreeMap<VReg, (usize, PrimOp, IntKind, VReg, VReg)> = BTreeMap::new();
        let mut local_consts = if bb_idx == 0 {
            BTreeMap::new()
        } else {
            bb0_consts.clone()
        };
        let mut interior_nodes: BTreeSet<VReg> = BTreeSet::new();

        for (i_idx, inst) in insts_snapshot.iter().enumerate() {
            if let SsaInst::ConstInt { dst, val } = inst
                && def_counts.get(*dst).copied() == Some(1)
            {
                local_consts.insert(*dst, *val);
            }
            if let Some((dst, op, kind, lhs, rhs)) = is_safe_add_sub(inst) {
                local_defs.insert(dst, (i_idx, op, kind, lhs, rhs));
            }
        }
        // Mark interior nodes whose sole use is another safe Add/Sub in this same block.
        for inst in &insts_snapshot {
            if let Some((_dst, _op, _kind, lhs, rhs)) = is_safe_add_sub(inst) {
                for child in [lhs, rhs] {
                    if child < n && use_counts[child] == 1 && local_defs.contains_key(&child) {
                        interior_nodes.insert(child);
                    }
                }
            }
        }

        let mut new_insts = Vec::with_capacity(insts_snapshot.len());
        for (i_idx, inst) in insts_snapshot.into_iter().enumerate() {
            let Some((dst, op, mut kind, lhs, rhs)) = is_safe_add_sub(&inst) else {
                new_insts.push(inst);
                continue;
            };
            if interior_nodes.contains(&dst) {
                new_insts.push(inst);
                continue;
            }

            // Flatten maximal Add/Sub tree rooted at `inst`. The new operations have the kind of
            // the old ones when it is the same for all of them.
            let mut const_sum = 0i64;
            let mut const_leaves = 0usize;
            let mut raw_terms: Vec<(bool, VReg)> = Vec::new();
            let mut stack: Vec<(bool, VReg, usize)> = Vec::new();
            match op {
                PrimOp::Add => {
                    stack.push((true, rhs, 0));
                    stack.push((true, lhs, 0));
                }
                PrimOp::Sub => {
                    stack.push((false, rhs, 0));
                    stack.push((true, lhs, 0));
                }
                _ => unreachable!(),
            }
            while let Some((sign, r, depth)) = stack.pop() {
                if let Some(&c) = local_consts.get(&r) {
                    const_sum = if sign {
                        const_sum.wrapping_add(c)
                    } else {
                        const_sum.wrapping_sub(c)
                    };
                    const_leaves += 1;
                } else if depth < 64
                    && r != dst
                    && r < n
                    && use_counts[r] == 1
                    && let Some(&(def_i, inner_op, inner_kind, il, ir)) = local_defs.get(&r)
                    && def_i < i_idx
                {
                    if inner_kind != kind {
                        kind = IntKind::Unresolved;
                    }
                    match inner_op {
                        PrimOp::Add => {
                            stack.push((sign, ir, depth + 1));
                            stack.push((sign, il, depth + 1));
                        }
                        PrimOp::Sub => {
                            stack.push((!sign, ir, depth + 1));
                            stack.push((sign, il, depth + 1));
                        }
                        _ => unreachable!(),
                    }
                } else {
                    raw_terms.push((sign, r));
                }
            }

            // Cancel opposite-sign pairs `(true, r)` and `(false, r)`.
            let mut pos_counts: BTreeMap<VReg, usize> = BTreeMap::new();
            let mut neg_counts: BTreeMap<VReg, usize> = BTreeMap::new();
            for &(sign, r) in &raw_terms {
                if sign {
                    *pos_counts.entry(r).or_insert(0) += 1;
                } else {
                    *neg_counts.entry(r).or_insert(0) += 1;
                }
            }
            let mut canceled = 0usize;
            let mut cancel_pos: BTreeMap<VReg, usize> = BTreeMap::new();
            let mut cancel_neg: BTreeMap<VReg, usize> = BTreeMap::new();
            for (r, &pc) in &pos_counts {
                if let Some(&nc) = neg_counts.get(r) {
                    let c = pc.min(nc);
                    if c > 0 {
                        canceled += c;
                        cancel_pos.insert(*r, c);
                        cancel_neg.insert(*r, c);
                    }
                }
            }
            let mut terms: Vec<(bool, VReg)> = Vec::new();
            for (sign, r) in raw_terms {
                let map = if sign {
                    &mut cancel_pos
                } else {
                    &mut cancel_neg
                };
                if let Some(cnt) = map.get_mut(&r)
                    && *cnt > 0
                {
                    *cnt -= 1;
                    continue;
                }
                terms.push((sign, r));
            }

            let mut hoisted_inv = false;
            let mut var_terms: Vec<(bool, VReg)> = Vec::new();
            if is_loop_with_preheader && bb_idx >= 1 {
                let mut inv_terms: Vec<(bool, VReg)> = Vec::new();
                for (sign, r) in terms {
                    if inv_vregs.contains(&r) {
                        inv_terms.push((sign, r));
                    } else {
                        var_terms.push((sign, r));
                    }
                }
                if inv_terms.len() >= 2
                    || (!inv_terms.is_empty() && const_sum != 0)
                    || (inv_terms.len() == 1 && var_terms.is_empty())
                {
                    hoisted_inv = true;
                    let target_vec = &mut hoisted_to_bb0;
                    if let Some(pos_idx) = inv_terms.iter().position(|&(s, _)| s) {
                        let (_, mut acc) = inv_terms.remove(pos_idx);
                        for (s, r) in inv_terms {
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: if s { PrimOp::Add } else { PrimOp::Sub },
                                kind,
                                lhs: acc,
                                rhs: r,
                            });
                            acc = next;
                        }
                        if const_sum != 0 {
                            let c_reg = alloc_scalar_vreg(func);
                            inv_vregs.insert(c_reg);
                            let (sub_op, c_val) = if const_sum < 0 && const_sum != i64::MIN {
                                (PrimOp::Sub, -const_sum)
                            } else {
                                (PrimOp::Add, const_sum)
                            };
                            target_vec.push(SsaInst::ConstInt {
                                dst: c_reg,
                                val: c_val,
                            });
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: sub_op,
                                kind,
                                lhs: acc,
                                rhs: c_reg,
                            });
                            acc = next;
                            const_sum = 0;
                        }
                        var_terms.push((true, acc));
                    } else {
                        // All inv_terms have negative sign.
                        let mut neg_acc = inv_terms[0].1;
                        for &(_, r) in inv_terms.iter().skip(1) {
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: PrimOp::Add,
                                kind,
                                lhs: neg_acc,
                                rhs: r,
                            });
                            neg_acc = next;
                        }
                        if const_sum != 0 {
                            let c_reg = alloc_scalar_vreg(func);
                            inv_vregs.insert(c_reg);
                            target_vec.push(SsaInst::ConstInt {
                                dst: c_reg,
                                val: const_sum,
                            });
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: PrimOp::Sub,
                                kind,
                                lhs: c_reg,
                                rhs: neg_acc,
                            });
                            const_sum = 0;
                            var_terms.push((true, next));
                        } else {
                            var_terms.push((false, neg_acc));
                        }
                    }
                } else {
                    // Restore original terms when not hoisting
                    for item in inv_terms {
                        var_terms.push(item);
                    }
                }
            } else {
                var_terms = terms;
            }

            let simplified = hoisted_inv
                || canceled > 0
                || const_leaves >= 2
                || (const_leaves == 1 && const_sum == 0);
            if !simplified {
                new_insts.push(inst);
                continue;
            }

            stats.cse_eliminated += 1;
            emit_linear_int_chain(func, &mut new_insts, dst, kind, var_terms, const_sum);
        }
        func.blocks[bb_idx].insts = new_insts;
    }

    if !hoisted_to_bb0.is_empty() {
        func.blocks[0].insts.extend(hoisted_to_bb0);
    }
}

pub(super) fn emit_linear_int_chain(
    func: &mut SsaFunc,
    out: &mut Vec<SsaInst>,
    dst: VReg,
    kind: IntKind,
    mut terms: Vec<(bool, VReg)>,
    mut const_sum: i64,
) {
    if terms.is_empty() {
        out.push(SsaInst::ConstInt {
            dst,
            val: const_sum,
        });
        return;
    }
    if terms.len() == 1 && terms[0].0 && const_sum == 0 {
        out.push(SsaInst::Copy {
            dst,
            src: terms[0].1,
        });
        return;
    }
    let mut acc = if let Some(pos_idx) = terms.iter().position(|&(s, _)| s) {
        terms.remove(pos_idx).1
    } else {
        let c_reg = if terms.is_empty() {
            dst
        } else {
            alloc_scalar_vreg(func)
        };
        out.push(SsaInst::ConstInt {
            dst: c_reg,
            val: const_sum,
        });
        const_sum = 0;
        c_reg
    };

    let has_tail_const = const_sum != 0;
    let total_steps = terms.len() + usize::from(has_tail_const);
    let mut step = 0usize;
    for (sign, r) in terms {
        step += 1;
        let out_dst = if step == total_steps {
            dst
        } else {
            alloc_scalar_vreg(func)
        };
        out.push(SsaInst::BinOp {
            dst: out_dst,
            op: if sign { PrimOp::Add } else { PrimOp::Sub },
            kind,
            lhs: acc,
            rhs: r,
        });
        acc = out_dst;
    }
    if has_tail_const {
        let c_reg = alloc_scalar_vreg(func);
        let (op, val) = if const_sum < 0 && const_sum != i64::MIN {
            (PrimOp::Sub, -const_sum)
        } else {
            (PrimOp::Add, const_sum)
        };
        out.push(SsaInst::ConstInt { dst: c_reg, val });
        out.push(SsaInst::BinOp {
            dst,
            op,
            kind,
            lhs: acc,
            rhs: c_reg,
        });
    }
}

#[cfg(test)]
mod tests;
