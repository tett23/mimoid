//! Removes the `Dup` and `Drop` of values that are known to be immediates (root ADR 0224).

use super::analysis::CfgAnalysis;
use super::*;

/// What the instructions of a function say about immediates, without the control flow.
pub(super) struct ImmediateFacts {
    /// Results that are always immediates.
    pub(super) small: BTreeSet<VReg>,
    /// Test results, each with the values that are immediates when it is true.
    pub(super) tests: BTreeMap<VReg, Vec<VReg>>,
}

/// Whether the literal fits in 63 bits.
fn fits_immediate(neg: bool, words: &[u64]) -> bool {
    let limit = (1u64 << 62) - u64::from(!neg);
    words.first().is_none_or(|w| *w <= limit) && words.iter().skip(1).all(|w| *w == 0)
}

pub(super) fn immediate_facts(func: &SsaFunc) -> ImmediateFacts {
    let mut small = BTreeSet::new();
    let mut tests: BTreeMap<VReg, Vec<VReg>> = BTreeMap::new();
    let mut ands = Vec::new();
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        match inst {
            SsaInst::BigIntLit { dst, neg, words } if fits_immediate(*neg, words) => {
                small.insert(*dst);
            }
            SsaInst::UnOp {
                dst,
                op: PrimOp::ExactFromSmall,
                ..
            } => {
                small.insert(*dst);
            }
            SsaInst::UnOp {
                dst,
                op: PrimOp::ExactIsSmall,
                arg,
                ..
            } => {
                tests.insert(*dst, vec![*arg]);
            }
            SsaInst::BinOp {
                dst,
                op: PrimOp::BitAnd,
                lhs,
                rhs,
                ..
            } => ands.push((*dst, [*lhs, *rhs])),
            _ => {}
        }
    }
    // The blocks may be in any order, so a `BitAnd` may come before its operands.
    let mut changed = !tests.is_empty();
    while changed {
        changed = false;
        for (dst, operands) in &ands {
            let tested: BTreeSet<VReg> = operands
                .iter()
                .filter_map(|v| tests.get(v))
                .flatten()
                .copied()
                .collect();
            if tested.len() > tests.get(dst).map_or(0, Vec::len) {
                tests.insert(*dst, tested.into_iter().collect());
                changed = true;
            }
        }
    }
    ImmediateFacts { small, tests }
}

/// Removes every `Dup` and `Drop` of a value that is known to be an immediate, and returns how
/// many it removed. Run it once, after [`analyze_local_allocs`].
pub fn elide_immediate_rc(program: &mut SsaProgram) -> usize {
    program.funcs.iter_mut().map(elide_in_func).sum()
}

fn elide_in_func(func: &mut SsaFunc) -> usize {
    let has_rc = func
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, SsaInst::Dup { .. } | SsaInst::Drop { .. }));
    if !has_rc {
        return 0;
    }
    let ImmediateFacts { small, tests } = immediate_facts(func);
    if small.is_empty() && tests.is_empty() {
        return 0;
    }
    // Per block, the values that a test showed to be immediates on the only way into it.
    let mut tested: Vec<&[VReg]> = vec![&[]; func.blocks.len()];
    let mut cfg = CfgAnalysis::new();
    if !tests.is_empty() {
        cfg.ensure_cfg(func);
        for block in &func.blocks {
            if let SsaTerm::CondBr {
                cond,
                then_target,
                else_target,
                ..
            } = &block.term
                && let Some(values) = tests.get(cond)
                && then_target != else_target
                && cfg.preds[*then_target].len() == 1
                // `preds` leaves out the entry of the function from its caller.
                && *then_target != 0
            {
                tested[*then_target] = values;
            }
        }
    }
    let is_tested: BTreeSet<VReg> = tested.iter().copied().flatten().copied().collect();
    let known = |v: VReg, mut block: BlockId| {
        if small.contains(&v) {
            return true;
        }
        if !is_tested.contains(&v) {
            return false;
        }
        loop {
            if tested[block].contains(&v) {
                return true;
            }
            match cfg.idom[block] {
                Some(up) if up != block => block = up,
                _ => return false,
            }
        }
    };
    let mut removed = 0;
    for (id, block) in func.blocks.iter_mut().enumerate() {
        block.insts.retain(|inst| {
            let gone = matches!(inst, SsaInst::Dup { src } | SsaInst::Drop { src }
                if known(*src, id));
            removed += usize::from(gone);
            !gone
        });
    }
    removed
}
