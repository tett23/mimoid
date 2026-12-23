use super::*;

/// unborrowing loops with a single monotonic fixpoint over typed mSSA.
/// Unified whole-program ownership and borrowing fixpoint analysis (root ADR 0146).
/// Replaces the separate `insert_shared_dups`, `propagate_owned_params`, and `TailCall`
/// inference passes.
pub fn analyze_ownership_and_borrowing(
    program: &mut SsaProgram,
) -> BTreeMap<String, OwnershipSummary> {
    let pub_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| f.is_pub && f.name != "main")
        .map(|f| f.name.clone())
        .collect();
    let trampoline_candidates: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| is_trampoline_candidate_func(f))
        .map(|f| f.name.clone())
        .collect();
    let mut indirect_targets: BTreeSet<String> = BTreeSet::new();
    let mut thunk_abi_targets: BTreeSet<String> = BTreeSet::new();
    let mut bounce_targets: BTreeSet<String> = BTreeSet::new();
    for func in &program.funcs {
        for b in &func.blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::MakeClosure { func: target, .. } => {
                        indirect_targets.insert(target.clone());
                    }
                    SsaInst::MakeBounceClosure { func: target, .. } => {
                        indirect_targets.insert(target.clone());
                        bounce_targets.insert(target.clone());
                    }
                    SsaInst::AllocThunk { func: target, .. }
                    | SsaInst::ThunkYield {
                        cont_func: target, ..
                    } => {
                        thunk_abi_targets.insert(target.clone());
                    }
                    _ => {}
                }
            }
        }
    }
    // Prototype D: what closures run owns its captures and arguments.
    let closure_owned: BTreeSet<String> = indirect_targets
        .iter()
        .filter(|n| !thunk_abi_targets.contains(*n) && !bounce_targets.contains(*n))
        .cloned()
        .collect();
    // Initialize borrowed_params cleanly from reuse + ABI boundary rules.
    for func in &mut program.funcs {
        if closures_consume() && closure_owned.contains(&func.name) {
            func.borrowed_params = BTreeSet::new();
        } else if indirect_targets.contains(&func.name) {
            func.borrowed_params = (0..func.params.len()).collect();
        } else if thunk_abi_targets.contains(&func.name) {
            // `__mimoid_force` borrows `cur` (param 0) and passes `forced_child` (param 1) owned (root ADR 0160).
            func.borrowed_params = BTreeSet::from([0]);
        } else if func.is_pub && func.name != "main" {
            func.borrowed_params = func
                .params
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, p)| {
                    !is_vreg_reused(&func.blocks, p)
                        && func.vreg_types.get(p) != Some(&ValType::Bytes)
                })
                .map(|(pi, _)| pi)
                .collect();
        } else {
            func.borrowed_params = func
                .params
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, p)| !is_vreg_reused(&func.blocks, p))
                .map(|(pi, _)| pi)
                .collect();
        }
    }

    // Every rule only takes a position out of `borrowed_params`, and none stops applying when
    // others are taken out. The result is therefore the same in any order, so each rule is read
    // once and a work list follows the positions it depends on.
    let index: BTreeMap<&str, usize> = program
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let tail_calls: Vec<Vec<usize>> = program
        .funcs
        .iter()
        .map(|f| {
            f.blocks
                .iter()
                .filter_map(|bb| match &bb.term {
                    SsaTerm::TailCall { func, .. } => index.get(func.as_str()).copied(),
                    _ => None,
                })
                .collect()
        })
        .collect();
    // The callee of a tail call reaches the caller iff both are in one component.
    let mut component = vec![0; program.funcs.len()];
    for (id, members) in tarjan_sccs(&tail_calls).into_iter().enumerate() {
        for f in members {
            component[f] = id;
        }
    }

    let own_dead = owns_dead_arguments();
    let mut positions = BorrowedPositions::new(&program.funcs);
    for (fi, func) in program.funcs.iter().enumerate() {
        if !indirect_targets.contains(&func.name)
            && !pub_fns.contains(&func.name)
            && !thunk_abi_targets.contains(&func.name)
        {
            for &pi in &func.borrowed_params {
                if let Some(&param) = func.params.get(pi) {
                    add_escapes(&mut positions, &index, func, (fi, pi), param);
                    // `__mimoid_force` keeps the thunk that it passes as parameter 0.
                    // A body with an unboxed result gets it from the wrapper that is passed it.
                    let forced = pi == 0
                        && (thunk_abi_targets.contains(&func.name)
                            || func.name.starts_with("__mimoid_thunk_"));
                    if own_dead && !forced && dead_during_call(func, param) {
                        positions.remove((fi, pi));
                    }
                }
            }
        }

        // Non-expanded TailCall cannot drop owned arguments in the caller after the call,
        // so the callee must accept those positions as owned (unless indirect closure target).
        let immortal = collect_immortal_vregs(func);
        for bb in &func.blocks {
            let SsaTerm::TailCall { func: callee, args } = &bb.term else {
                continue;
            };
            let Some(&ci) = index.get(callee.as_str()) else {
                continue;
            };
            if indirect_targets.contains(callee.as_str()) {
                continue;
            }
            let will_expand = !pub_fns.contains(callee.as_str())
                && !trampoline_candidates.contains(func.name.as_str())
                && !trampoline_candidates.contains(callee.as_str())
                && component[ci] != component[fi];
            // `SmallInt` arguments never expand the call, and an exported function
            // keeps borrowing them so that C callers see no early release.
            let callee_pub = pub_fns.contains(callee.as_str());
            for (idx, &a) in args.iter().enumerate() {
                let ty = func.vreg_types.get(a).copied();
                let transfers = if ty == Some(ValType::SmallInt) {
                    !callee_pub
                } else {
                    !will_expand
                };
                if transfers && ty.is_some_and(is_rc_managed_type) && !immortal.contains(&a) {
                    match func.params.iter().position(|&p| p == a) {
                        Some(pi) => positions.remove_after((ci, idx), (fi, pi)),
                        None => positions.remove((ci, idx)),
                    }
                }
            }
        }
    }
    for (fi, pi) in positions.finish() {
        program.funcs[fi].borrowed_params.remove(&pi);
    }

    program
        .funcs
        .iter()
        .map(|f| {
            let borrowed_params = f.borrowed_params.clone();
            let unique_params: BTreeSet<usize> = f
                .unique_params
                .iter()
                .copied()
                .filter(|pi| !borrowed_params.contains(pi))
                .collect();
            let consumed_params: BTreeSet<usize> = (0..f.params.len())
                .filter(|pi| !borrowed_params.contains(pi))
                .collect();
            (
                f.name.clone(),
                OwnershipSummary {
                    borrowed_params,
                    unique_params,
                    consumed_params,
                },
            )
        })
        .collect()
}

/// A parameter: the index of the function and the position.
type Position = (usize, usize);

/// ADR 0252 prototype. `MIMOID_0252_OFF` lists the rules to turn off, to measure each: `A`
/// (exports), `B` (arguments), `C` (thunks), `D` (closures), and `E`
/// (closures opened in place).
fn rule_is_on(rule: char) -> bool {
    static OFF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    !OFF.get_or_init(|| std::env::var("MIMOID_0252_OFF").unwrap_or_default())
        .contains(rule)
}

/// Rule A: an executable exports its entry only.
pub fn exports_entry_only() -> bool {
    rule_is_on('A')
}

/// Rule B: a function owns an argument that is dead before one of its calls ends.
fn owns_dead_arguments() -> bool {
    rule_is_on('B')
}

/// Rule C: the body of a thunk takes the captures out of it.
pub(super) fn thunks_give_captures() -> bool {
    rule_is_on('C')
}

/// Rule D: what a closure runs owns the captures and the arguments.
pub fn closures_consume() -> bool {
    rule_is_on('D')
}

/// Rule E, with rule D: an adapter opens a shared closure itself, and leaves alone the captures
/// that cannot be pointers.
pub fn closures_open_in_place() -> bool {
    rule_is_on('E')
}

/// The borrowed positions of all functions, and which of them stop being borrowed with which.
struct BorrowedPositions {
    borrowed: Vec<BTreeSet<usize>>,
    /// The positions to take out once the key is out.
    dependents: BTreeMap<Position, Vec<Position>>,
    removed: Vec<Position>,
}

impl BorrowedPositions {
    fn new(funcs: &[SsaFunc]) -> Self {
        Self {
            borrowed: funcs.iter().map(|f| f.borrowed_params.clone()).collect(),
            dependents: BTreeMap::new(),
            removed: Vec::new(),
        }
    }

    fn remove(&mut self, at: Position) {
        if self.borrowed[at.0].remove(&at.1) {
            self.removed.push(at);
        }
    }

    /// Takes `at` out once `cause` is not borrowed.
    fn remove_after(&mut self, at: Position, cause: Position) {
        if self.borrowed[cause.0].contains(&cause.1) {
            self.dependents.entry(cause).or_default().push(at);
        } else {
            self.remove(at);
        }
    }

    /// Follows the dependents and returns every position taken out.
    fn finish(mut self) -> Vec<Position> {
        let mut next = 0;
        while let Some(&at) = self.removed.get(next) {
            next += 1;
            for dependent in self.dependents.remove(&at).unwrap_or_default() {
                self.remove(dependent);
            }
        }
        self.removed
    }
}

/// Prototype B: whether some call or `Force` runs after the last use of `param`, so that
/// borrowing it would keep it alive for the whole call.
fn dead_during_call(func: &SsaFunc, param: VReg) -> bool {
    if !func
        .vreg_types
        .get(param)
        .copied()
        .is_some_and(is_rc_managed_type)
    {
        return false;
    }
    let (live_in, live_out) = compute_liveness_bitset(func);
    let nbits = func.num_vregs;
    // The registers that hold the parameter at each block entry are found by following the
    // edges, so a loop variable stops counting once it is given another value.
    let mut holds: Vec<Option<BTreeSet<VReg>>> = vec![None; func.blocks.len()];
    let mut work = vec![(0, BTreeSet::from([param]))];
    let mut visits = vec![0_u8; func.blocks.len()];
    while let Some((bi, entry)) = work.pop() {
        visits[bi] += 1;
        if visits[bi] > 8 {
            continue;
        }
        let bb = &func.blocks[bi];
        let entry: BTreeSet<VReg> = entry
            .into_iter()
            .filter(|&v| {
                bb.params.contains(&v) || live_in[bi].contains(v) || (bi == 0 && v == param)
            })
            .collect();
        match &holds[bi] {
            Some(old) if *old == entry => continue,
            // Two paths with different holders: only a real difference matters, keep the first.
            Some(old) if old.is_superset(&entry) && !entry.is_empty() => continue,
            _ => {}
        }
        if holds[bi].as_ref().is_some_and(BTreeSet::is_empty) {
            continue;
        }
        holds[bi] = Some(entry.clone());
        let mut cur = entry;
        let (_, after) = live_after_inst_bitset(bb, &live_out[bi], nbits);
        for (i, inst) in bb.insts.iter().enumerate() {
            if let SsaInst::Copy { dst, src } = inst
                && cur.contains(src)
            {
                cur.insert(*dst);
            }
            if matches!(
                inst,
                SsaInst::Call { .. } | SsaInst::ApplyClosure { .. } | SsaInst::Force { .. }
            ) && !cur.iter().any(|&v| after[i].contains(v))
                && !uses_any(inst, &cur)
            {
                return true;
            }
        }
        let inputs = term_inputs(&bb.term);
        match &bb.term {
            SsaTerm::TailCall { .. } | SsaTerm::TailApplyClosure { .. } => {
                if !inputs.iter().any(|v| cur.contains(v)) {
                    return true;
                }
            }
            SsaTerm::Br { target, args } => {
                work.push((*target, forward_holders(func, &cur, *target, args)));
            }
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                work.push((
                    *then_target,
                    forward_holders(func, &cur, *then_target, then_args),
                ));
                work.push((
                    *else_target,
                    forward_holders(func, &cur, *else_target, else_args),
                ));
            }
            _ => {}
        }
    }
    false
}

fn uses_any(inst: &SsaInst, regs: &BTreeSet<VReg>) -> bool {
    let mut found = false;
    for_each_inst_input(inst, |r| found |= regs.contains(&r));
    found
}

fn forward_holders(
    func: &SsaFunc,
    cur: &BTreeSet<VReg>,
    target: BlockId,
    args: &[VReg],
) -> BTreeSet<VReg> {
    let params = &func.blocks[target].params;
    let mut out: BTreeSet<VReg> = cur
        .iter()
        .copied()
        .filter(|v| !params.contains(v))
        .collect();
    for (p, a) in params.iter().zip(args) {
        if cur.contains(a) {
            out.insert(*p);
        }
    }
    out
}

/// Takes the parameter `at` out when it, or an alias of it, is stored, returned, reused, or
/// passed to a position that is not borrowed.
fn add_escapes(
    positions: &mut BorrowedPositions,
    index: &BTreeMap<&str, usize>,
    func: &SsaFunc,
    at: Position,
    param: VReg,
) {
    let aliases = vreg_aliases(&func.blocks, param);
    let any = |regs: &[VReg]| regs.iter().any(|r| aliases.contains(r));
    let mut pass = |callee: &str, args: &[VReg]| {
        for (ai, _) in args.iter().enumerate().filter(|(_, a)| aliases.contains(a)) {
            match index.get(callee) {
                Some(&ci) => positions.remove_after(at, (ci, ai)),
                None => positions.remove(at),
            }
        }
    };
    let mut escapes = false;
    for b in &func.blocks {
        for inst in &b.insts {
            escapes |= match inst {
                SsaInst::AllocCon { fields, .. }
                | SsaInst::MakeClosure {
                    captures: fields, ..
                }
                | SsaInst::MakeBounceClosure {
                    captures: fields, ..
                }
                | SsaInst::AllocThunk {
                    captures: fields, ..
                } => any(fields),
                SsaInst::AllocReuse { token, fields, .. } => aliases.contains(token) || any(fields),
                SsaInst::DropReuse { src, .. } => aliases.contains(src),
                SsaInst::StoreField { val, .. } | SsaInst::ExcThrow { val } => {
                    aliases.contains(val)
                }
                SsaInst::Call { func, args, .. } => {
                    pass(func, args);
                    false
                }
                _ => false,
            };
        }
        match &b.term {
            SsaTerm::Return { val } => escapes |= aliases.contains(val),
            SsaTerm::TailCall { func, args } => pass(func, args),
            _ => {}
        }
    }
    if escapes {
        positions.remove(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(name: String, arity: usize, insts: Vec<SsaInst>, term: SsaTerm) -> SsaFunc {
        SsaFunc {
            name,
            is_pub: false,
            params: (0..arity).collect(),
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts,
                term,
            }],
            num_vregs: 8,
            vreg_types: vec![ValType::HeapPtr; 8],
            ret_type: ValType::HeapPtr,
            purity: Purity::TotalPure,
        }
    }

    fn program(funcs: Vec<SsaFunc>) -> SsaProgram {
        SsaProgram {
            funcs,
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
            reachable_ctors: None,
            origins: Vec::new(),
            thunk_origins: BTreeMap::new(),
            cafs: Vec::new(),
        }
    }

    /// `f0` calls `f1` and so on. The last function returns its first parameter and reads the
    /// second.
    fn chain(steps: usize, ring: bool) -> Vec<SsaFunc> {
        (0..steps)
            .map(|i| {
                let term = if i + 1 < steps || ring {
                    SsaTerm::TailCall {
                        func: format!("f{}", (i + 1) % steps),
                        args: vec![0, 1],
                    }
                } else {
                    SsaTerm::Return { val: 0 }
                };
                func(format!("f{i}"), 2, Vec::new(), term)
            })
            .collect()
    }

    fn borrowed(funcs: Vec<SsaFunc>) -> Vec<BTreeSet<usize>> {
        let mut program = program(funcs);
        let summary = analyze_ownership_and_borrowing(&mut program);
        program
            .funcs
            .iter()
            .map(|f| {
                assert_eq!(f.borrowed_params, summary[&f.name].borrowed_params);
                f.borrowed_params.clone()
            })
            .collect()
    }

    /// The result of the last function goes through the whole chain. With a pass over all
    /// functions for each step, this takes hours.
    #[test]
    fn long_tail_call_chain_is_linear() {
        const STEPS: usize = 5000;
        let only_second = vec![BTreeSet::from([1]); STEPS];
        assert_eq!(borrowed(chain(STEPS, false)), only_second);
        let mut backward = chain(STEPS, false);
        backward.reverse();
        assert_eq!(borrowed(backward), only_second);
    }

    #[test]
    fn ring_of_tail_calls_owns_what_it_is_given() {
        // Nothing owned goes in, so both parameters stay borrowed.
        let mut funcs = chain(4, true);
        assert_eq!(borrowed(funcs.clone()), vec![BTreeSet::from([0, 1]); 4]);
        // One function passes a new value as the second argument.
        funcs[2].blocks[0].insts.push(SsaInst::AllocCon {
            dst: 5,
            tag: 0,
            fields: Vec::new(),
            is_local: false,
        });
        funcs[2].blocks[0].term = SsaTerm::TailCall {
            func: "f3".to_owned(),
            args: vec![0, 5],
        };
        assert_eq!(borrowed(funcs), vec![BTreeSet::from([0]); 4]);
    }
}
