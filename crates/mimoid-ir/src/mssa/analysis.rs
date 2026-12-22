use super::*;
pub use crate::sym::tarjan_sccs;

/// Cached per-function CFG topology, dominator tree, and `BitSet` liveness analysis.
///
/// Passes that mutate the CFG must call [`CfgAnalysis::invalidate_cfg`]; passes
/// that mutate instructions or terminators without changing edges must call
/// [`CfgAnalysis::invalidate_liveness`].
#[derive(Debug, Clone, Default)]
pub struct CfgAnalysis {
    pub rpo_order: Vec<BlockId>,
    pub preds: Vec<Vec<BlockId>>,
    pub succs: Vec<Vec<BlockId>>,
    pub idom: Vec<Option<BlockId>>,
    pub live_in: Vec<BitSet>,
    pub live_out: Vec<BitSet>,
    cfg_valid: bool,
    liveness_valid: bool,
}

impl CfgAnalysis {
    /// Creates an empty, invalidated analysis cache.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rpo_order: Vec::new(),
            preds: Vec::new(),
            succs: Vec::new(),
            idom: Vec::new(),
            live_in: Vec::new(),
            live_out: Vec::new(),
            cfg_valid: false,
            liveness_valid: false,
        }
    }

    /// Invalidates cached CFG topology, dominators, and liveness.
    pub fn invalidate_cfg(&mut self) {
        self.cfg_valid = false;
        self.liveness_valid = false;
    }

    /// Invalidates cached liveness while retaining CFG topology and dominators.
    pub fn invalidate_liveness(&mut self) {
        self.liveness_valid = false;
    }

    /// Ensures `rpo_order`, `preds`, `succs`, and `idom` match `func`.
    pub fn ensure_cfg(&mut self, func: &SsaFunc) {
        if self.cfg_valid {
            return;
        }
        let n = func.blocks.len();
        self.succs = func
            .blocks
            .iter()
            .map(|bb| term_targets(&bb.term))
            .collect();
        self.preds = vec![Vec::new(); n];
        if n == 0 {
            self.rpo_order.clear();
            self.idom.clear();
            self.cfg_valid = true;
            return;
        }

        let mut visited = vec![false; n];
        let mut postorder = Vec::with_capacity(n);
        let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
        visited[0] = true;
        while let Some((u, idx)) = stack.last_mut() {
            let u_val = *u;
            if *idx < self.succs[u_val].len() {
                let v = self.succs[u_val][*idx];
                *idx += 1;
                if v < n && !visited[v] {
                    visited[v] = true;
                    stack.push((v, 0));
                }
            } else {
                postorder.push(u_val);
                stack.pop();
            }
        }
        postorder.reverse();
        self.rpo_order = postorder;

        let mut rpo_idx = vec![usize::MAX; n];
        for (pos, &b) in self.rpo_order.iter().enumerate() {
            rpo_idx[b] = pos;
        }
        for (u, u_succs) in self.succs.iter().enumerate() {
            if rpo_idx[u] == usize::MAX {
                continue;
            }
            for &v in u_succs {
                if v < n && rpo_idx[v] != usize::MAX {
                    self.preds[v].push(u);
                }
            }
        }

        let raw_idom = compute_idom_from_cfg(n, &self.rpo_order, &rpo_idx, &self.preds);
        self.idom = raw_idom
            .into_iter()
            .map(|p| (p != usize::MAX).then_some(p))
            .collect();
        self.cfg_valid = true;
    }

    /// Ensures `live_in` and `live_out` match `func`, reusing cached `succs`.
    pub fn ensure_liveness(&mut self, func: &SsaFunc) {
        if self.liveness_valid {
            return;
        }
        self.ensure_cfg(func);
        let n = func.blocks.len();
        let nbits = func.num_vregs;
        let mut blk_uses = vec![BitSet::with_bits(nbits); n];
        let mut blk_defs = vec![BitSet::with_bits(nbits); n];
        for (bi, bb) in func.blocks.iter().enumerate() {
            for &p in &bb.params {
                blk_defs[bi].insert(p);
            }
            for inst in &bb.insts {
                for_each_inst_input(inst, |r| {
                    if !blk_defs[bi].contains(r) {
                        blk_uses[bi].insert(r);
                    }
                });
                if let Some(dst) = inst_dst(inst) {
                    blk_defs[bi].insert(dst);
                }
            }
            for r in term_inputs(&bb.term) {
                if !blk_defs[bi].contains(r) {
                    blk_uses[bi].insert(r);
                }
            }
        }
        let (live_in, live_out) =
            compute_liveness_bitsets(nbits, &blk_uses, &blk_defs, &self.succs);
        self.live_in = live_in;
        self.live_out = live_out;
        self.liveness_valid = true;
    }
}

/// Solves backward dataflow liveness over precomputed per-block `uses`, `defs`, and `succs`
/// using compact [`BitSet`]s.
///
/// Returns `(live_in, live_out)` indexed by block ID. Out-of-bounds successor indices are ignored.
#[must_use]
pub fn compute_liveness_bitsets(
    nbits: usize,
    blk_uses: &[BitSet],
    blk_defs: &[BitSet],
    blk_succs: &[Vec<BlockId>],
) -> (Vec<BitSet>, Vec<BitSet>) {
    let n = blk_succs.len();
    debug_assert_eq!(blk_uses.len(), n);
    debug_assert_eq!(blk_defs.len(), n);
    let mut live_in = vec![BitSet::with_bits(nbits); n];
    let mut live_out = vec![BitSet::with_bits(nbits); n];
    let mut out_set = BitSet::with_bits(nbits);
    let mut cur = BitSet::with_bits(nbits);
    let mut changed = true;
    while changed {
        changed = false;
        for bb_idx in (0..n).rev() {
            out_set.clear();
            for &succ in &blk_succs[bb_idx] {
                if let Some(s_in) = live_in.get(succ) {
                    out_set.union_with(s_in);
                }
            }
            cur.copy_from(&out_set);
            cur.difference_with(&blk_defs[bb_idx]);
            cur.union_with(&blk_uses[bb_idx]);
            if out_set != live_out[bb_idx] || cur != live_in[bb_idx] {
                live_out[bb_idx].copy_from(&out_set);
                live_in[bb_idx].copy_from(&cur);
                changed = true;
            }
        }
    }
    (live_in, live_out)
}

/// Computes backward liveness (`live_in[bb]`, `live_out[bb]`) for `func` using compact `BitSet`s.
pub(super) fn compute_liveness_bitset(func: &SsaFunc) -> (Vec<BitSet>, Vec<BitSet>) {
    let mut analysis = CfgAnalysis::new();
    analysis.ensure_liveness(func);
    (analysis.live_in, analysis.live_out)
}

pub(super) fn live_after_inst_bitset(
    bb: &SsaBlock,
    live_out: &BitSet,
    nbits: usize,
) -> (BitSet, Vec<BitSet>) {
    let mut live_after_inst = vec![BitSet::new(); bb.insts.len()];
    let mut live = BitSet::with_bits(nbits);
    live.copy_from(live_out);
    for r in term_inputs(&bb.term) {
        live.insert(r);
    }
    for i in (0..bb.insts.len()).rev() {
        live_after_inst[i].copy_from(&live);
        if let Some(dst) = inst_dst(&bb.insts[i]) {
            live.remove(dst);
        }
        for_each_inst_input(&bb.insts[i], |r| {
            live.insert(r);
        });
    }
    (live, live_after_inst)
}

pub(super) fn compute_idom_from_cfg(
    n: usize,
    rpo: &[usize],
    rpo_idx: &[usize],
    preds: &[Vec<usize>],
) -> Vec<usize> {
    let mut idom = vec![usize::MAX; n];
    idom[0] = 0;

    let intersect = |mut b1: usize, mut b2: usize, idom: &[usize], rpo_idx: &[usize]| -> usize {
        while b1 != b2 {
            while rpo_idx[b1] > rpo_idx[b2] {
                b1 = idom[b1];
            }
            while rpo_idx[b2] > rpo_idx[b1] {
                b2 = idom[b2];
            }
        }
        b1
    };

    let mut changed = true;
    while changed {
        changed = false;
        for &b in rpo {
            if b == 0 {
                continue;
            }
            let mut new_idom = usize::MAX;
            for &p in &preds[b] {
                if idom[p] != usize::MAX {
                    new_idom = if new_idom == usize::MAX {
                        p
                    } else {
                        intersect(p, new_idom, &idom, rpo_idx)
                    };
                }
            }
            if new_idom != usize::MAX && idom[b] != new_idom {
                idom[b] = new_idom;
                changed = true;
            }
        }
    }
    idom
}

pub(super) fn compute_idom_rpo(func: &SsaFunc) -> Vec<usize> {
    let mut analysis = CfgAnalysis::new();
    analysis.ensure_cfg(func);
    analysis
        .idom
        .into_iter()
        .map(|p| p.unwrap_or(usize::MAX))
        .collect()
}

pub(super) fn dominates(idom: &[usize], a: BlockId, mut b: BlockId) -> bool {
    if a >= idom.len() || b >= idom.len() || idom[a] == usize::MAX || idom[b] == usize::MAX {
        return false;
    }
    loop {
        if a == b {
            return true;
        }
        let parent = idom[b];
        if parent == b || parent == usize::MAX {
            return false;
        }
        b = parent;
    }
}

/// The value of each register that a single `ConstInt` defines, and nothing else.
#[must_use]
pub fn const_int_regs(func: &SsaFunc) -> Vec<Option<i64>> {
    let mut defs = vec![0u32; func.num_vregs];
    let mut vals = vec![None; func.num_vregs];
    let params = func
        .params
        .iter()
        .chain(func.blocks.iter().flat_map(|b| &b.params));
    for &p in params {
        if let Some(d) = defs.get_mut(p) {
            *d += 1;
        }
    }
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        let Some(dst) = inst_dst(inst).filter(|&d| d < func.num_vregs) else {
            continue;
        };
        defs[dst] += 1;
        if let SsaInst::ConstInt { val, .. } = inst {
            vals[dst] = Some(*val);
        }
    }
    vals.into_iter()
        .zip(defs)
        .map(|(v, n)| v.filter(|_| n == 1))
        .collect()
}

/// Verifies that every use in `func` is dominated by its definition: a value that is not would be
/// live on entry without being a parameter.
pub fn verify_ssa_dominance(func: &SsaFunc) -> Result<(), String> {
    let mut cfg = CfgAnalysis::new();
    cfg.ensure_liveness(func);
    let undefined: Vec<VReg> = cfg.live_in[0]
        .iter()
        .filter(|v| !func.params.contains(v))
        .collect();
    if undefined.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{}: used before definition: {undefined:?}",
            func.name
        ))
    }
}
