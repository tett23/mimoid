//! Sharing of Wasm locals between registers (root ADR 0228).

use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Where each register is alive, as an interval of positions in the layout order.
struct Ranges {
    /// `usize::MAX` for a register that the function never mentions.
    from: Vec<usize>,
    to: Vec<usize>,
    /// Whether the register may be read before it is defined.
    undefined: Vec<bool>,
}

impl Ranges {
    fn include(&mut self, v: VReg, at: usize) {
        self.from[v] = self.from[v].min(at);
        self.to[v] = self.to[v].max(at);
    }
}

/// The registers that appear in more than one block, and whether each of the others is read
/// before it is defined.
fn split_by_block(func: &SsaFunc, num_vregs: usize) -> (Vec<VReg>, Vec<bool>) {
    let mut home = vec![usize::MAX; num_vregs];
    let mut is_across = vec![false; num_vregs];
    let mut across = Vec::new();
    let mut undefined = vec![false; num_vregs];
    let mut see = |v: VReg, b: BlockId, reads: bool| {
        if home[v] == usize::MAX {
            home[v] = b;
            undefined[v] = reads;
        } else if home[v] != b && !is_across[v] {
            is_across[v] = true;
            across.push(v);
        }
    };
    for (b, bb) in func.blocks.iter().enumerate() {
        for &v in &bb.params {
            see(v, b, false);
        }
        for inst in &bb.insts {
            for_each_inst_input(inst, |v| see(v, b, true));
            if let Some(v) = inst_dst(inst) {
                see(v, b, false);
            }
        }
        for v in term_inputs(&bb.term) {
            see(v, b, true);
        }
    }
    // For these, the layout order does not tell whether a definition comes first.
    for &v in &across {
        undefined[v] = false;
    }
    (across, undefined)
}

/// Only registers that appear in more than one block are followed through the blocks, one at a
/// time, so the memory grows with the size of the function and not with registers times blocks.
fn live_ranges(func: &SsaFunc) -> Ranges {
    let num_vregs = func
        .params
        .iter()
        .map(|&p| p + 1)
        .fold(func.num_vregs, usize::max);
    let (across, undefined) = split_by_block(func, num_vregs);
    let mut index = vec![usize::MAX; num_vregs];
    for (i, &v) in across.iter().enumerate() {
        index[v] = i;
    }
    let mut ranges = Ranges {
        from: vec![usize::MAX; num_vregs],
        to: vec![0; num_vregs],
        undefined,
    };

    // For each register in `across`, the blocks that read it before defining it and the blocks
    // that define it, in ascending order.
    let mut reads: Vec<Vec<BlockId>> = vec![Vec::new(); across.len()];
    let mut defs = reads.clone();
    let mut preds: Vec<Vec<BlockId>> = vec![Vec::new(); func.blocks.len()];
    let mut bounds = Vec::with_capacity(func.blocks.len());
    let mut at = 0;
    for (b, bb) in func.blocks.iter().enumerate() {
        for target in term_targets(&bb.term) {
            preds[target].push(b);
        }
        let define = |v: VReg, defs: &mut [Vec<BlockId>]| {
            if let Some(defs) = defs.get_mut(index[v])
                && defs.last() != Some(&b)
            {
                defs.push(b);
            }
        };
        let mut read = |v: VReg, defs: &[Vec<BlockId>]| {
            if let Some(reads) = reads.get_mut(index[v])
                && defs[index[v]].last() != Some(&b)
                && reads.last() != Some(&b)
            {
                reads.push(b);
            }
        };
        let entry = at;
        for &v in &bb.params {
            ranges.include(v, at);
            define(v, &mut defs);
        }
        for inst in &bb.insts {
            at += 1;
            for_each_inst_input(inst, |v| {
                ranges.include(v, at);
                read(v, &defs);
            });
            if let Some(v) = inst_dst(inst) {
                ranges.include(v, at);
                define(v, &mut defs);
            }
        }
        at += 1;
        for v in term_inputs(&bb.term) {
            ranges.include(v, at);
            read(v, &defs);
        }
        bounds.push((entry, at));
        at += 1;
    }

    // Follow each register from its reads back to its definitions.
    let mut seen = vec![usize::MAX; func.blocks.len()];
    for (i, &v) in across.iter().enumerate() {
        let mut work = std::mem::take(&mut reads[i]);
        for &b in &work {
            seen[b] = i;
        }
        while let Some(b) = work.pop() {
            ranges.include(v, bounds[b].0);
            ranges.undefined[v] |= b == 0;
            for &p in &preds[b] {
                ranges.include(v, bounds[p].1);
                if seen[p] != i && defs[i].binary_search(&p).is_err() {
                    seen[p] = i;
                    work.push(p);
                }
            }
        }
    }
    for &p in &func.params {
        ranges.undefined[p] = false;
    }
    ranges
}

/// The registers other than parameters that are alive at the entry of the function, so that
/// some path may read them before it defines them. Blocks that no path reaches do not count: the
/// code after a call that never returns may read a result that nothing defines.
#[must_use]
pub fn undefined_reads(func: &SsaFunc) -> Vec<VReg> {
    let undefined = live_ranges(func).undefined;
    let mut found = BTreeSet::new();
    let mut reached = vec![false; func.blocks.len()];
    let mut work = vec![0];
    while let Some(b) = work.pop() {
        if b >= reached.len() || std::mem::replace(&mut reached[b], true) {
            continue;
        }
        let bb = &func.blocks[b];
        let mut read = |v: VReg| {
            if undefined[v] {
                found.insert(v);
            }
        };
        for inst in &bb.insts {
            for_each_inst_input(inst, &mut read);
        }
        term_inputs(&bb.term).into_iter().for_each(read);
        work.extend(term_targets(&bb.term));
    }
    found.into_iter().collect()
}

/// Gives registers whose ranges do not overlap the same local.
/// Registers that already have a local, or are in `skip`, are left alone.
/// Returns the next free local.
///
/// A register without a local has `u32::MAX` in `locals`; a register that the function never
/// mentions keeps it. A register that may be read before it is defined gets a local of its own,
/// which still holds the initial 0.
pub fn share_locals(func: &SsaFunc, locals: &mut [u32], skip: &[bool], next: u32) -> u32 {
    let ranges = live_ranges(func);
    let mut next = next;
    let mut order: Vec<VReg> = (0..locals.len().min(ranges.from.len()))
        .filter(|&v| {
            ranges.from[v] != usize::MAX
                && locals[v] == u32::MAX
                && !skip.get(v).copied().unwrap_or(false)
        })
        .collect();
    order.sort_unstable_by_key(|&v| (ranges.from[v], v));
    let mut free: Vec<u32> = Vec::new();
    let mut busy: BinaryHeap<Reverse<(usize, u32)>> = BinaryHeap::new();
    for v in order {
        if ranges.undefined[v] {
            locals[v] = next;
            next += 1;
            continue;
        }
        // An instruction may write its result before it has read every input, so a local is
        // free only after the position where the last range ended.
        while let Some(&Reverse((end, local))) = busy.peek()
            && end < ranges.from[v]
        {
            busy.pop();
            free.push(local);
        }
        let local = free.pop().unwrap_or_else(|| {
            next += 1;
            next - 1
        });
        locals[v] = local;
        busy.push(Reverse((ranges.to[v], local)));
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::ValType;
    use crate::mcore::{IntKind, PrimOp, Purity};

    fn func(params: usize, num_vregs: usize, blocks: Vec<SsaBlock>) -> SsaFunc {
        SsaFunc {
            name: "f".to_owned(),
            is_pub: true,
            params: (0..params).collect(),
            borrowed_params: Default::default(),
            unique_params: Default::default(),
            returns_bounce: false,
            step_func: None,
            blocks,
            num_vregs,
            vreg_types: vec![ValType::Scalar; num_vregs],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }
    }
    fn block(id: BlockId, params: &[VReg], insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
        SsaBlock {
            id,
            params: params.to_vec(),
            insts,
            term,
        }
    }
    fn add(dst: VReg, lhs: VReg, rhs: VReg) -> SsaInst {
        SsaInst::BinOp {
            dst,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs,
            rhs,
        }
    }
    fn br(target: BlockId, args: &[VReg]) -> SsaTerm {
        SsaTerm::Br {
            target,
            args: args.to_vec(),
        }
    }
    fn cond(cond: VReg, then: (BlockId, &[VReg]), els: (BlockId, &[VReg])) -> SsaTerm {
        SsaTerm::CondBr {
            cond,
            then_target: then.0,
            then_args: then.1.to_vec(),
            else_target: els.0,
            else_args: els.1.to_vec(),
        }
    }
    const fn ret(val: VReg) -> SsaTerm {
        SsaTerm::Return { val }
    }

    fn shared(f: &SsaFunc) -> (Vec<u32>, u32) {
        let mut locals = vec![u32::MAX; f.num_vregs];
        for &p in &f.params {
            locals[p] = p as u32;
        }
        let next = share_locals(
            f,
            &mut locals,
            &vec![false; f.num_vregs],
            f.params.len() as u32,
        );
        (locals, next)
    }

    /// Pairs of registers that have the same local although one is written while the other is
    /// alive or is read by the same instruction. Goes backwards through the blocks and does not
    /// look at the ranges of `share_locals`.
    fn conflicts(f: &SsaFunc, locals: &[u32]) -> Vec<(VReg, VReg)> {
        let mut live_in: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); f.blocks.len()];
        let mut found = BTreeSet::new();
        loop {
            let before = live_in.clone();
            for (b, bb) in f.blocks.iter().enumerate().rev() {
                let mut live: BTreeSet<VReg> = term_targets(&bb.term)
                    .into_iter()
                    .flat_map(|t| before[t].iter().copied())
                    .chain(term_inputs(&bb.term))
                    .collect();
                let mut write = |v: VReg, others: &mut dyn Iterator<Item = VReg>| {
                    found.extend(
                        others
                            .filter(|&o| o != v && locals[o] == locals[v])
                            .map(|o| (v.min(o), v.max(o))),
                    );
                };
                for inst in bb.insts.iter().rev() {
                    let mut inputs = Vec::new();
                    for_each_inst_input(inst, |v| inputs.push(v));
                    if let Some(v) = inst_dst(inst) {
                        write(v, &mut live.iter().chain(&inputs).copied());
                        live.remove(&v);
                    }
                    live.extend(inputs);
                }
                for &v in &bb.params {
                    write(v, &mut live.iter().chain(&bb.params).copied());
                }
                for v in &bb.params {
                    live.remove(v);
                }
                live_in[b] = live;
            }
            if live_in == before {
                return found.into_iter().collect();
            }
        }
    }

    /// Checks the assignment and returns it with the number of locals.
    fn checked(f: &SsaFunc) -> (Vec<u32>, u32) {
        assert_eq!(undefined_reads(f), Vec::<VReg>::new());
        let (locals, next) = shared(f);
        assert_eq!(conflicts(f, &locals), vec![], "{locals:?}");
        (locals, next)
    }

    #[test]
    fn adr0228_i2_i3_live_registers_have_own_locals() {
        // A chain needs two locals, because the last use of a value defines the next one.
        let chain = func(
            1,
            7,
            vec![block(
                0,
                &[],
                (1..7).map(|v| add(v, v - 1, v - 1)).collect(),
                ret(6),
            )],
        );
        let (locals, next) = checked(&chain);
        assert_eq!(next, 3);
        assert!(locals.windows(2).all(|w| w[0] != w[1]), "{locals:?}");

        // 1 is defined before the loop and read only inside; 6 ends before the back edge, where
        // the loop still needs 1. 7 and 8 come after the loop.
        let around = func(
            1,
            9,
            vec![
                block(0, &[], vec![add(1, 0, 0), add(2, 0, 1)], br(1, &[2])),
                block(1, &[3], vec![add(4, 3, 1)], cond(4, (2, &[]), (3, &[]))),
                block(2, &[], vec![add(5, 4, 4), add(6, 5, 5)], br(1, &[6])),
                block(3, &[], vec![add(7, 4, 4), add(8, 7, 7)], ret(8)),
            ],
        );
        let (locals, next) = checked(&around);
        assert!([2, 3, 4, 5, 6].iter().all(|&v| locals[v] != locals[1]));
        assert!(next < 9);

        // The branch at the end of block 3 goes back to block 1 in the layout, which reads 1.
        let backwards = func(
            1,
            8,
            vec![
                block(0, &[], vec![add(1, 0, 0)], br(3, &[])),
                block(1, &[], vec![add(2, 1, 0)], ret(2)),
                block(2, &[], vec![add(3, 0, 0)], ret(3)),
                block(
                    3,
                    &[],
                    vec![add(4, 0, 0), add(5, 4, 4)],
                    cond(5, (1, &[]), (2, &[])),
                ),
            ],
        );
        checked(&backwards);

        // Two parameters that a loop swaps.
        let swap = func(
            1,
            6,
            vec![
                block(0, &[], vec![add(1, 0, 0), add(2, 1, 0)], br(1, &[1, 2])),
                block(1, &[3, 4], vec![], cond(3, (1, &[4, 3]), (2, &[]))),
                block(2, &[], vec![add(5, 3, 4)], ret(5)),
            ],
        );
        let (locals, _) = checked(&swap);
        assert_ne!(locals[3], locals[4]);

        // 3 is a parameter that nothing reads, and 4 a result that nothing reads.
        let unused = func(
            1,
            7,
            vec![
                block(0, &[], vec![add(1, 0, 0), add(2, 0, 1)], br(1, &[2])),
                block(1, &[3], vec![add(4, 0, 0), add(5, 1, 1)], ret(5)),
            ],
        );
        let (locals, _) = checked(&unused);
        assert_ne!(locals[1], locals[3]);
        assert_ne!(locals[1], locals[4]);
        // 6 is never mentioned.
        assert_eq!(locals[6], u32::MAX);
    }

    #[test]
    fn adr0228_i1_given_locals_and_skipped_registers_are_kept() {
        let f = func(
            1,
            4,
            vec![block(
                0,
                &[],
                vec![add(1, 0, 0), add(2, 1, 1), add(3, 2, 2)],
                ret(3),
            )],
        );
        let mut locals = vec![9, u32::MAX, u32::MAX, u32::MAX];
        let next = share_locals(&f, &mut locals, &[false, false, true, false], 10);
        assert_eq!(locals[0], 9);
        assert_eq!(locals[2], u32::MAX);
        // 1 ends where 2 starts, before 3 starts.
        assert_eq!((locals[1], locals[3], next), (10, 10, 11));
    }

    #[test]
    fn adr0228_i2_checker_reports_wrong_sharing() {
        let f = func(
            1,
            5,
            vec![
                block(0, &[], vec![add(1, 0, 0), add(2, 0, 0)], br(1, &[2])),
                block(1, &[3], vec![add(4, 1, 3)], ret(4)),
            ],
        );
        assert_eq!(conflicts(&f, &[0, 1, 2, 3, 4]), vec![]);
        // 1 is alive where 2 is written, and at the entry of block 1.
        assert_eq!(conflicts(&f, &[0, 1, 1, 3, 4]), vec![(1, 2)]);
        assert_eq!(conflicts(&f, &[0, 1, 2, 1, 4]), vec![(1, 3)]);
        // 4 is written by the instruction that reads 3.
        assert_eq!(conflicts(&f, &[0, 1, 2, 3, 3]), vec![(3, 4)]);
    }

    #[test]
    fn adr0228_i6_undefined_reads_are_reported() {
        // 1 and 2 end before 4 starts; nothing defines 3.
        let one_block = func(
            1,
            6,
            vec![block(
                0,
                &[],
                vec![add(1, 0, 0), add(2, 1, 1), add(4, 3, 0), add(5, 4, 4)],
                ret(5),
            )],
        );
        // Only one side of the branch defines 3.
        let one_side = func(
            1,
            6,
            vec![
                block(
                    0,
                    &[],
                    vec![add(1, 0, 0), add(2, 1, 1)],
                    cond(2, (1, &[]), (2, &[])),
                ),
                block(1, &[], vec![add(3, 0, 0)], br(2, &[])),
                block(2, &[], vec![add(4, 3, 0), add(5, 4, 4)], ret(5)),
            ],
        );
        for f in [&one_block, &one_side] {
            assert_eq!(undefined_reads(f), vec![3]);
            let (locals, _) = shared(f);
            assert!(
                [0, 1, 2, 4, 5].iter().all(|&v| locals[v] != locals[3]),
                "{locals:?}"
            );
            assert!(locals[4] == locals[1] || locals[4] == locals[2]);
        }
        let both_sides = func(
            1,
            5,
            vec![
                block(0, &[], vec![], cond(0, (1, &[]), (2, &[]))),
                block(1, &[], vec![add(1, 0, 0)], br(3, &[1])),
                block(2, &[], vec![add(2, 0, 0)], br(3, &[2])),
                block(3, &[3], vec![add(4, 3, 0)], ret(4)),
            ],
        );
        assert_eq!(undefined_reads(&both_sides), Vec::<VReg>::new());

        // No path reaches block 1, which reads 1.
        let unreachable = func(
            1,
            3,
            vec![
                block(0, &[], vec![], ret(0)),
                block(1, &[], vec![add(2, 1, 0)], ret(2)),
            ],
        );
        assert_eq!(undefined_reads(&unreachable), Vec::<VReg>::new());
    }
}
