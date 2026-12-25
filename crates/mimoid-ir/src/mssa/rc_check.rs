//! Test-only check that `Dup`, `Drop`, and ownership transfers balance on every path
//! (root ADR 0174).

use super::rc_immediate::{ImmediateFacts, immediate_facts};
use super::*;

/// Result of [`check_rc_balance`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RcBalance {
    /// One line per place where the owned references do not add up.
    pub errors: Vec<String>,
    /// `SmallInt` values left to a borrowing tail-call target (exception of ADR 0174 I6).
    pub known_leaks: usize,
}

/// Owned references per register. A register without an entry owns nothing.
type Owned = BTreeMap<VReg, i64>;

/// Compares the owned references with the releases on every path of every function.
///
/// Counted types come from [`ValType::trace_in_ptr_mask`], not from the predicate of the
/// Perceus pass, so the check also finds types the pass forgets. Apply it before
/// [`lower_trampolines`], and once more after [`analyze_local_allocs`].
#[must_use]
pub fn check_rc_balance(program: &SsaProgram) -> RcBalance {
    check(program, false)
}

/// The same comparison as [`check_rc_balance`], without the values that are known to be
/// immediates on the path. Apply it after [`elide_immediate_rc`] (root ADR 0224).
///
/// It follows the paths instead of the dominators that the pass uses, so it finds a value that
/// the pass takes for an immediate in the wrong place.
#[must_use]
pub fn check_rc_balance_without_immediates(program: &SsaProgram) -> RcBalance {
    check(program, true)
}

fn check(program: &SsaProgram, skip_immediates: bool) -> RcBalance {
    let borrowed: BTreeMap<String, BTreeSet<usize>> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), f.borrowed_params.clone()))
        .collect();
    let mut out = RcBalance::default();
    for func in &program.funcs {
        let (errors, leaks) =
            FuncCheck::new(func, &borrowed, skip_immediates, &program.closure_cycles).run();
        out.errors
            .extend(errors.into_iter().map(|e| format!("{}: {e}", func.name)));
        out.known_leaks += leaks;
    }
    out
}

/// The places where a cycle collection could start between a `DropReuse` and the `Dup`s of the
/// fields that it left without a counted reference, one line each (ADR 0209 I9).
#[must_use]
pub fn check_reuse_windows(program: &SsaProgram) -> Vec<String> {
    // A collection starts in `__mimoid_cyc_new` only, which runs for `MakeCyclic`, for a new
    // mutable cell, or in a callee.
    let may_collect = |inst: &SsaInst| {
        matches!(
            inst,
            SsaInst::MakeCyclic { .. }
                | SsaInst::Call { .. }
                | SsaInst::ApplyClosure { .. }
                | SsaInst::ApplyClosureStep { .. }
                | SsaInst::ApplyBounce { .. }
                | SsaInst::Force { .. }
                | SsaInst::HostCall { .. }
                | SsaInst::UnOp {
                    op: PrimOp::RefNew,
                    ..
                }
                | SsaInst::BinOp {
                    op: PrimOp::ArrayNew,
                    ..
                }
                | SsaInst::UnOp {
                    op: PrimOp::ArrayUnshare,
                    ..
                }
        )
    };
    let mut errors = Vec::new();
    for func in &program.funcs {
        for bb in &func.blocks {
            for (at, inst) in bb.insts.iter().enumerate() {
                let SsaInst::DropReuse { src, .. } = inst else {
                    continue;
                };
                let fields: BTreeSet<VReg> = all_insts(func)
                    .filter_map(|i| match i {
                        SsaInst::LoadField { dst, src: s, .. } if s == src => Some(*dst),
                        _ => None,
                    })
                    .collect();
                let is_field_dup =
                    |i: &SsaInst| matches!(i, SsaInst::Dup { src } if fields.contains(src));
                let SsaTerm::CondBr {
                    then_target,
                    else_target,
                    ..
                } = &bb.term
                else {
                    continue;
                };
                for (dups, other) in [(then_target, else_target), (else_target, then_target)] {
                    let block = &func.blocks[*dups];
                    let Some(last) = block.insts.iter().rposition(is_field_dup) else {
                        continue;
                    };
                    // The block of the shared case joins the other one.
                    if !matches!(&block.term, SsaTerm::Br { target, .. } if target == other) {
                        continue;
                    }
                    if bb.insts[at + 1..]
                        .iter()
                        .chain(&block.insts[..last])
                        .any(may_collect)
                    {
                        errors.push(format!(
                            "{}: a collection may start after the DropReuse of v{src} in bb{}",
                            func.name, bb.id
                        ));
                    }
                }
            }
        }
    }
    errors
}

fn all_insts(func: &SsaFunc) -> impl Iterator<Item = &SsaInst> {
    func.blocks.iter().flat_map(|b| b.insts.iter())
}

fn block_edges(term: &SsaTerm) -> Vec<(BlockId, &[VReg])> {
    match term {
        SsaTerm::Br { target, args } => vec![(*target, args)],
        SsaTerm::CondBr {
            then_target,
            then_args,
            else_target,
            else_args,
            ..
        } => vec![(*then_target, then_args), (*else_target, else_args)],
        _ => Vec::new(),
    }
}

/// Registers read from a cell that a `DropReuse` takes over. Their references move out of
/// the cell without a `Dup` (root ADR 0146), so they are not counted here.
fn reused_cell_vregs(func: &SsaFunc) -> BTreeSet<VReg> {
    let mut out = BTreeSet::new();
    for inst in all_insts(func) {
        if let SsaInst::DropReuse { dst_token, src, .. } = inst {
            out.extend([*dst_token, *src]);
        }
    }
    if out.is_empty() {
        return out;
    }
    loop {
        let before = out.len();
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::LoadField { dst, src, .. } | SsaInst::Copy { dst, src } = inst
                    && out.contains(src)
                {
                    out.insert(*dst);
                }
            }
            for (target, args) in block_edges(&bb.term) {
                if let Some(tb) = func.blocks.iter().find(|b| b.id == target) {
                    for (&p, a) in tb.params.iter().zip(args) {
                        if out.contains(a) {
                            out.insert(p);
                        }
                    }
                }
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Local constructors that each register may refer to.
fn local_con_roots(func: &SsaFunc) -> BTreeMap<VReg, BTreeSet<VReg>> {
    let mut roots: BTreeMap<VReg, BTreeSet<VReg>> = all_insts(func)
        .filter_map(|i| match i {
            SsaInst::AllocCon {
                dst,
                is_local: true,
                ..
            } => Some((*dst, BTreeSet::from([*dst]))),
            _ => None,
        })
        .collect();
    if roots.is_empty() {
        return roots;
    }
    let mut aliases: Vec<(VReg, VReg)> = Vec::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                SsaInst::Copy { dst, src } | SsaInst::Force { dst, src } => {
                    aliases.push((*dst, *src));
                }
                SsaInst::Select {
                    dst,
                    then_val,
                    else_val,
                    ..
                } => aliases.extend([(*dst, *then_val), (*dst, *else_val)]),
                _ => {}
            }
        }
        for (target, args) in block_edges(&bb.term) {
            if let Some(tb) = func.blocks.iter().find(|b| b.id == target) {
                aliases.extend(tb.params.iter().copied().zip(args.iter().copied()));
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &(dst, src) in &aliases {
            if let Some(from) = roots.get(&src).cloned() {
                let to = roots.entry(dst).or_default();
                let before = to.len();
                to.extend(from);
                changed |= to.len() != before;
            }
        }
    }
    roots
}

struct FuncCheck<'a> {
    func: &'a SsaFunc,
    borrowed: &'a BTreeMap<String, BTreeSet<usize>>,
    cycles: &'a ClosureCycles,
    borrowed_params: BTreeSet<VReg>,
    uncounted: BTreeSet<VReg>,
    local_fields: BTreeMap<VReg, &'a [VReg]>,
    local_roots: BTreeMap<VReg, BTreeSet<VReg>>,
    facts: Option<ImmediateFacts>,
    /// Values that are immediates here on the path, which are not counted.
    immediate: BTreeSet<VReg>,
    errors: BTreeSet<String>,
    known_leaks: usize,
}

/// What a path knows at the start of a block.
#[derive(Clone)]
struct PathState {
    owned: Owned,
    immediate: BTreeSet<VReg>,
}

impl PathState {
    /// Joins the state of another path into this one, and returns whether this one changed.
    /// A value that is an immediate on one path only takes its count from the other.
    fn join(&mut self, other: &Self) -> bool {
        let mut changed = false;
        let lost: Vec<VReg> = self
            .immediate
            .difference(&other.immediate)
            .copied()
            .collect();
        for v in lost {
            self.immediate.remove(&v);
            match other.owned.get(&v) {
                Some(&count) => self.owned.insert(v, count),
                None => self.owned.remove(&v),
            };
            changed = true;
        }
        changed
    }

    /// The counts that differ between two paths, for values that are immediates on neither.
    fn differs(&self, other: &Self) -> bool {
        let count = |state: &Self, v: &VReg| state.owned.get(v).copied().unwrap_or(0);
        self.owned
            .keys()
            .chain(other.owned.keys())
            .filter(|v| !self.immediate.contains(v) && !other.immediate.contains(v))
            .any(|v| count(self, v) != count(other, v))
    }

    fn held(&self) -> Owned {
        self.owned
            .iter()
            .filter(|(_, c)| **c != 0)
            .map(|(v, c)| (*v, *c))
            .collect()
    }
}

impl<'a> FuncCheck<'a> {
    fn new(
        func: &'a SsaFunc,
        borrowed: &'a BTreeMap<String, BTreeSet<usize>>,
        skip_immediates: bool,
        cycles: &'a ClosureCycles,
    ) -> Self {
        let local_fields: BTreeMap<VReg, &[VReg]> = all_insts(func)
            .filter_map(|i| match i {
                SsaInst::AllocCon {
                    dst,
                    fields,
                    is_local: true,
                    ..
                } => Some((*dst, fields.as_slice())),
                _ => None,
            })
            .collect();
        // A local cell and its copies have no reference count of their own.
        let mut uncounted: BTreeSet<VReg> = local_fields.keys().copied().collect();
        let mut changed = !uncounted.is_empty();
        while changed {
            changed = false;
            for inst in all_insts(func) {
                if let SsaInst::Copy { dst, src } = inst
                    && uncounted.contains(src)
                {
                    changed |= uncounted.insert(*dst);
                }
            }
        }
        uncounted.extend(collect_immortal_vregs(func));
        uncounted.extend(reused_cell_vregs(func));
        Self {
            func,
            borrowed,
            cycles,
            borrowed_params: func
                .borrowed_params
                .iter()
                .filter_map(|&i| func.params.get(i).copied())
                .collect(),
            uncounted,
            local_fields,
            local_roots: local_con_roots(func),
            facts: skip_immediates.then(|| immediate_facts(func)),
            immediate: BTreeSet::new(),
            errors: BTreeSet::new(),
            known_leaks: 0,
        }
    }

    fn counted(&self, v: VReg) -> bool {
        self.func
            .vreg_types
            .get(v)
            .copied()
            .is_some_and(ValType::trace_in_ptr_mask)
            && !self.uncounted.contains(&v)
            && !self.immediate.contains(&v)
    }

    fn acquire(&self, owned: &mut Owned, v: VReg) {
        if self.counted(v) {
            *owned.entry(v).or_insert(0) += 1;
        }
    }

    fn release(&mut self, owned: &mut Owned, v: VReg, at: &str) {
        if !self.counted(v) {
            return;
        }
        let count = owned.entry(v).or_insert(0);
        *count -= 1;
        if *count < 0 {
            self.errors
                .insert(format!("{at} releases v{v} without owning it"));
        }
    }

    fn run(mut self) -> (BTreeSet<String>, usize) {
        let func = self.func;
        let Some(entry) = func.blocks.first() else {
            return (self.errors, 0);
        };
        let mut owned = Owned::new();
        for &p in &func.params {
            if !self.borrowed_params.contains(&p) {
                self.acquire(&mut owned, p);
            }
        }
        let blocks: BTreeMap<BlockId, &SsaBlock> = func.blocks.iter().map(|b| (b.id, b)).collect();
        let mut seen: BTreeMap<BlockId, PathState> = BTreeMap::new();
        // Entries that reached 0 stay in `owned`, so later uses are reported.
        let start = PathState {
            owned,
            immediate: BTreeSet::new(),
        };
        let mut work = vec![(entry.id, start)];
        while let Some((id, state)) = work.pop() {
            let state = match seen.entry(id) {
                std::collections::btree_map::Entry::Vacant(e) => e.insert(state).clone(),
                std::collections::btree_map::Entry::Occupied(mut e) => {
                    let first = e.get_mut();
                    if first.differs(&state) {
                        self.errors.insert(format!(
                            "bb{id} is reached owning {:?} and also {:?}",
                            first.held(),
                            state.held()
                        ));
                    }
                    if !first.join(&state) {
                        continue;
                    }
                    first.clone()
                }
            };
            let PathState {
                mut owned,
                immediate,
            } = state;
            self.immediate = immediate;
            let Some(&bb) = blocks.get(&id) else {
                continue;
            };
            for (n, inst) in bb.insts.iter().enumerate() {
                self.note_result(inst);
                self.step(&mut owned, bb, n, inst);
            }
            let at = format!("bb{id} terminator");
            let here = self.immediate.clone();
            for (edge, (target, args)) in block_edges(&bb.term).into_iter().enumerate() {
                let mut next = owned.clone();
                if edge == 0 {
                    self.note_true_branch(&mut next, &bb.term);
                }
                for &a in args {
                    self.release(&mut next, a, &at);
                }
                let params = blocks.get(&target).map_or(&[][..], |b| &b.params);
                let known: Vec<bool> = args.iter().map(|a| self.immediate.contains(a)).collect();
                for (&p, known) in params.iter().zip(known) {
                    if known {
                        self.immediate.insert(p);
                    } else {
                        self.immediate.remove(&p);
                    }
                }
                for &p in params {
                    self.acquire(&mut next, p);
                }
                let immediate = std::mem::replace(&mut self.immediate, here.clone());
                let next = PathState {
                    owned: next,
                    immediate,
                };
                work.push((target, next));
            }
            self.leave(owned, &bb.term, &at);
        }
        (self.errors, self.known_leaks)
    }

    /// Records whether the result of `inst` is an immediate.
    fn note_result(&mut self, inst: &SsaInst) {
        let (Some(facts), Some(dst)) = (&self.facts, inst_dst(inst)) else {
            return;
        };
        let known = match inst {
            SsaInst::Copy { src, .. } => self.immediate.contains(src),
            SsaInst::Select {
                then_val, else_val, ..
            } => self.immediate.contains(then_val) && self.immediate.contains(else_val),
            _ => facts.small.contains(&dst),
        };
        if known {
            self.immediate.insert(dst);
        } else {
            self.immediate.remove(&dst);
        }
    }

    /// Records the values that `term` tested, for its true branch.
    fn note_true_branch(&mut self, owned: &mut Owned, term: &SsaTerm) {
        if let (Some(facts), SsaTerm::CondBr { cond, .. }) = (&self.facts, term) {
            for v in facts.tests.get(cond).into_iter().flatten() {
                // An immediate has no reference to release.
                owned.remove(v);
                self.immediate.insert(*v);
            }
        }
    }

    fn step(&mut self, owned: &mut Owned, bb: &SsaBlock, n: usize, inst: &SsaInst) {
        let at = format!("bb{}[{n}]", bb.id);
        match inst {
            SsaInst::Dup { src } => return self.acquire(owned, *src),
            SsaInst::Drop { src } => return self.release(owned, *src, &at),
            _ => {}
        }
        self.check_uses(owned, inst, &at);
        match inst {
            // The fields stay owned by their registers until the cell is dropped, where
            // `analyze_local_allocs` put one `Drop` per field.
            SsaInst::AllocCon { is_local: true, .. } => return,
            SsaInst::Copy { dst, src } => {
                // The pass moves the reference unless it adds a `Dup` of the copy. A copy
                // that nobody reads leaves the reference with `src`.
                let stays = match bb.insts.get(n + 1) {
                    Some(SsaInst::Dup { src: next }) => next == dst,
                    Some(SsaInst::Drop { src: next }) => next == src,
                    _ => false,
                };
                if !stays && owned.get(src).is_some_and(|c| *c > 0) {
                    self.release(owned, *src, &at);
                    self.acquire(owned, *dst);
                }
                return;
            }
            _ => {}
        }
        for v in perceus_inst_consuming_args(inst, self.borrowed) {
            self.release(owned, v, &at);
        }
        if let SsaInst::Call { func, args, .. } = inst {
            self.check_lent(owned, func, args, &at);
        }
        // `LoadField` and `Select` borrow; the pass puts a `Dup` after them when needed.
        if !matches!(inst, SsaInst::LoadField { .. } | SsaInst::Select { .. })
            && let Some(dst) = inst_dst(inst)
        {
            self.acquire(owned, dst);
        }
    }

    /// Reports operands whose references were all given away, and reads of a local cell
    /// whose field was already released.
    fn check_uses(&mut self, owned: &Owned, inst: &SsaInst, at: &str) {
        let released = |v: &VReg| owned.get(v) == Some(&0);
        if let SsaInst::LoadField { src, index, .. } = inst {
            for con in self.local_roots.get(src).into_iter().flatten() {
                if let Some(field) = self.local_fields.get(con).and_then(|f| f.get(*index))
                    && self.counted(*field)
                    && released(field)
                {
                    self.errors.insert(format!(
                        "{at} reads field {index} of v{src} after v{field} was released"
                    ));
                }
            }
        }
        let mut dead: Vec<VReg> = Vec::new();
        for_each_inst_input(inst, |v| {
            if released(&v) && !self.borrowed_params.contains(&v) {
                dead.push(v);
            }
        });
        for v in dead {
            if self.counted(v) {
                self.errors
                    .insert(format!("{at} uses v{v} after it was released"));
            }
        }
    }

    /// Reports arguments that a call lends while it gives their last reference away. The callee
    /// can release the value and read it afterwards.
    fn check_lent(&mut self, owned: &Owned, callee: &str, args: &[VReg], at: &str) {
        for v in lent_args(callee, args, self.borrowed) {
            if self.counted(v) && !self.borrowed_params.contains(&v) && owned.get(&v) == Some(&0) {
                self.errors.insert(format!(
                    "{at} lends v{v} to {callee} and gives its last reference away"
                ));
            }
        }
    }

    fn leave(&mut self, mut owned: Owned, term: &SsaTerm, at: &str) {
        let consumed: Vec<VReg> = match term {
            SsaTerm::Return { val } => vec![*val],
            SsaTerm::TailCall { func, args } => {
                let borrowed = self.borrowed.get(func);
                args.iter()
                    .enumerate()
                    .filter(|(i, _)| borrowed.is_none_or(|b| !b.contains(i)))
                    .map(|(_, &a)| a)
                    .collect()
            }
            // The trampoline driver releases what a CPS function hands to its continuation.
            SsaTerm::TailApplyClosure { .. }
                if is_trampoline_candidate_func(self.func, self.cycles) =>
            {
                term_inputs(term)
                    .into_iter()
                    .filter(|v| owned.get(v).is_some_and(|c| *c > 0))
                    .collect()
            }
            SsaTerm::TailApplyClosure { .. } => Vec::new(),
            SsaTerm::Br { .. }
            | SsaTerm::CondBr { .. }
            | SsaTerm::Trap
            | SsaTerm::RuntimeFail { .. } => return,
        };
        for &v in &consumed {
            self.release(&mut owned, v, at);
        }
        if let SsaTerm::TailCall { func, args } = term {
            self.check_lent(&owned, func, args, at);
        }
        if matches!(
            term,
            SsaTerm::TailCall { .. } | SsaTerm::TailApplyClosure { .. }
        ) {
            for v in BTreeSet::from_iter(term_inputs(term)) {
                if self.func.vreg_types.get(v) == Some(&ValType::SmallInt)
                    && owned.get(&v) == Some(&1)
                    && !consumed.contains(&v)
                {
                    owned.remove(&v);
                    self.known_leaks += 1;
                }
            }
        }
        for (v, count) in owned {
            if count > 0 {
                self.errors
                    .insert(format!("{at} leaves {count} reference(s) of v{v}"));
            }
        }
    }
}
