use super::*;

/// unborrowing loops with a single monotonic fixpoint over typed mSSA.
/// Unified whole-program ownership and borrowing fixpoint analysis (root ADR 0146).
/// Replaces the separate `insert_shared_dups`, `propagate_owned_params`, and `TailCall`
/// inference passes.
pub fn analyze_ownership_and_borrowing(
    program: &mut SsaProgram,
) -> BTreeMap<String, OwnershipSummary> {
    let tail_calls = TailCalls::new(program);
    let given = tail_callees_given_values(program, &tail_calls);
    let mut indirect_targets: BTreeSet<String> = BTreeSet::new();
    let mut thunk_abi_targets: BTreeSet<String> = BTreeSet::new();
    for func in &program.funcs {
        for b in &func.blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::MakeClosure { func: target, .. }
                    | SsaInst::MakeBounceClosure { func: target, .. } => {
                        indirect_targets.insert(target.clone());
                        // The entry replaces the code of the closure, so it borrows too.
                        if let Some(entry) = program.closure_cycles.entry(target) {
                            indirect_targets.insert(entry.to_owned());
                        }
                        // Its entry forwards borrowed arguments to the original (ADR 0237).
                        if let Some(origin) = program.closure_cycles.forwarded_origin(target)
                            && !given.contains(origin)
                        {
                            indirect_targets.insert(origin.to_owned());
                        }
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
    // Initialize borrowed_params cleanly from reuse + ABI boundary rules.
    for func in &mut program.funcs {
        if indirect_targets.contains(&func.name) {
            func.borrowed_params = (0..func.params.len()).collect();
        } else if thunk_abi_targets.contains(&func.name) {
            // `__mimoid_force` borrows `cur` (param 0) and passes `forced_child` (param 1) owned (root ADR 0160).
            func.borrowed_params = BTreeSet::from([0]);
        } else if program.closure_cycles.is_direct(&func.name) {
            // A direct call on a cycle leaves nothing to release after it (ADR 0237).
            func.borrowed_params = BTreeSet::new();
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

    let mut positions = BorrowedPositions::new(&program.funcs);
    for (fi, func) in program.funcs.iter().enumerate() {
        if !indirect_targets.contains(&func.name)
            && !is_exported(func)
            && !thunk_abi_targets.contains(&func.name)
        {
            for &pi in &func.borrowed_params {
                if let Some(&param) = func.params.get(pi) {
                    add_escapes(&mut positions, &index, func, (fi, pi), param);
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
            for (idx, &a) in args.iter().enumerate() {
                let ty = func.vreg_types.get(a).copied();
                let gives = ty.is_some_and(|ty| tail_calls.give(fi, ci, ty));
                if gives && !immortal.contains(&a) {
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

fn is_exported(func: &SsaFunc) -> bool {
    func.is_pub && func.name != "main"
}

/// What the tail calls of a program do with the arguments that the caller owns (ADR 0146).
///
/// The borrowed parameters and the entries of closures both follow from this: a function that is
/// given a value owns it, and the code of a closure borrows its arguments, so one function cannot
/// be both.
struct TailCalls {
    index: BTreeMap<String, usize>,
    component: Vec<usize>,
    exported: Vec<bool>,
    trampolined: Vec<bool>,
}

impl TailCalls {
    fn new(program: &SsaProgram) -> Self {
        let funcs = &program.funcs;
        let names = funcs.iter().enumerate();
        let index: BTreeMap<&str, usize> = names.map(|(i, f)| (f.name.as_str(), i)).collect();
        let is_trampolined = |f| is_trampoline_candidate_func(f, &program.closure_cycles);
        Self {
            component: tail_call_components(funcs, &index),
            exported: funcs.iter().map(is_exported).collect(),
            trampolined: funcs.iter().map(is_trampolined).collect(),
            index: index
                .into_iter()
                .map(|(name, i)| (name.to_owned(), i))
                .collect(),
        }
    }

    /// Whether `expand_non_transferring_tail_calls` may make a call, `Drop`, and `Return` of the
    /// tail call. Otherwise the caller cannot release anything after it.
    fn may_expand(&self, caller: usize, callee: usize) -> bool {
        !self.exported[callee]
            && !self.trampolined[caller]
            && !self.trampolined[callee]
            && self.component[callee] != self.component[caller]
    }

    /// Whether the callee gets the reference of an owned argument of type `ty`. A `SmallInt`
    /// never expands the call, and an exported function keeps borrowing it so that C callers see
    /// no early release.
    fn give(&self, caller: usize, callee: usize, ty: ValType) -> bool {
        is_rc_managed_type(ty)
            && if ty == ValType::SmallInt {
                !self.exported[callee]
            } else {
                !self.may_expand(caller, callee)
            }
    }
}

/// The functions that some tail call gives an argument to while it leaves the frame of the caller.
fn tail_callees_given_values(program: &SsaProgram, tail_calls: &TailCalls) -> BTreeSet<String> {
    let mut given = BTreeSet::new();
    for (caller, func) in program.funcs.iter().enumerate() {
        for bb in &func.blocks {
            let SsaTerm::TailCall { func: name, args } = &bb.term else {
                continue;
            };
            let Some(&callee) = tail_calls.index.get(name) else {
                continue;
            };
            let is_given = |a: &VReg| {
                let ty = func.vreg_types.get(*a).copied();
                ty.is_some_and(|ty| tail_calls.give(caller, callee, ty))
            };
            if !tail_calls.may_expand(caller, callee) && args.iter().any(is_given) {
                given.insert(name.clone());
            }
        }
    }
    given
}

/// Gives every function that is both the code of a closure and in `tail_callees_given_values` an
/// entry of its own for the closure.
///
/// The code of a closure borrows its arguments, and such a function has to own them. The entry
/// borrows them and calls the function.
pub(super) fn separate_closure_entries(program: &mut SsaProgram) {
    let given = tail_callees_given_values(program, &TailCalls::new(program));
    if given.is_empty() {
        return;
    }
    let mut names: BTreeSet<String> = program.funcs.iter().map(|f| f.name.clone()).collect();
    let mut entries: BTreeMap<String, String> = BTreeMap::new();
    for f in &mut program.funcs {
        for inst in f.blocks.iter_mut().flat_map(|bb| &mut bb.insts) {
            if let SsaInst::MakeClosure { func, .. } | SsaInst::MakeBounceClosure { func, .. } =
                inst
                && given.contains(func.as_str())
            {
                let entry = entries
                    .entry(func.clone())
                    .or_insert_with(|| fresh_name(&mut names, &format!("{func}__entry")));
                func.clone_from(entry);
            }
        }
    }
    for (target, entry) in entries {
        let Some(f) = program.funcs.iter().find(|f| f.name == target) else {
            continue;
        };
        let types: Vec<ValType> = f
            .params
            .iter()
            .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
            .collect();
        let wrapper = build_closure_wrapper(entry, &target, &types, f.ret_type, f.purity);
        program.funcs.push(wrapper);
    }
}

/// The component of each function in the graph of the tail calls. The callee of a tail call
/// reaches the caller iff both are in one component.
fn tail_call_components(funcs: &[SsaFunc], index: &BTreeMap<&str, usize>) -> Vec<usize> {
    let tail_calls: Vec<Vec<usize>> = funcs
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
    let mut component = vec![0; funcs.len()];
    for (id, members) in tarjan_sccs(&tail_calls).into_iter().enumerate() {
        for f in members {
            component[f] = id;
        }
    }
    component
}

/// A parameter: the index of the function and the position.
type Position = (usize, usize);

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
                SsaInst::UnOp {
                    op: crate::mcore::PrimOp::ArrayUnshare,
                    arg,
                    ..
                } => aliases.contains(arg),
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
            closure_cycles: Default::default(),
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

    #[test]
    fn code_of_a_closure_in_a_ring_owns_what_it_is_given() {
        let mut funcs = chain(2, true);
        // `f1` gives `f0` a new value, and `f0` is also the code of a closure.
        funcs[1].blocks[0].insts.push(SsaInst::AllocCon {
            dst: 5,
            tag: 0,
            fields: Vec::new(),
            is_local: false,
        });
        funcs[1].blocks[0].term = SsaTerm::TailCall {
            func: "f0".to_owned(),
            args: vec![0, 5],
        };
        let make = SsaInst::MakeClosure {
            dst: 5,
            func: "f0".to_owned(),
            captures: Vec::new(),
        };
        funcs.push(func(
            "g".to_owned(),
            1,
            vec![make],
            SsaTerm::Return { val: 5 },
        ));
        let mut program = program(funcs);
        separate_closure_entries(&mut program);
        let made = &program.funcs[2].blocks[0].insts[0];
        assert!(matches!(made, SsaInst::MakeClosure { func, .. } if func == "f0__entry"));
        let summary = analyze_ownership_and_borrowing(&mut program);
        assert_eq!(summary["f0"].borrowed_params, BTreeSet::from([0]));
        assert_eq!(summary["f1"].borrowed_params, BTreeSet::from([0]));
        assert_eq!(summary["f0__entry"].borrowed_params, BTreeSet::from([0, 1]));
    }

    /// The entry takes the place of the code of the closure, so it borrows its arguments even
    /// when the function that it calls owns them (ADR 0237).
    #[test]
    fn entry_of_a_closure_on_a_cycle_borrows() {
        let make = |code: &str| SsaInst::MakeClosure {
            dst: 5,
            func: code.to_owned(),
            captures: vec![0],
        };
        let call = |callee: &str| SsaTerm::TailCall {
            func: callee.to_owned(),
            args: vec![5, 1],
        };
        let apply = SsaTerm::TailApplyClosure {
            closure: 0,
            args: vec![1],
        };
        // `f` and `g` give each other a new closure, `g` may apply what it is given, and `f` is
        // the code of the closures too.
        let test = SsaInst::LoadTag { dst: 2, src: 1 };
        let branch = SsaTerm::CondBr {
            cond: 2,
            then_target: 1,
            then_args: Vec::new(),
            else_target: 2,
            else_args: Vec::new(),
        };
        let mut g = func("g".to_owned(), 2, vec![test], branch);
        g.vreg_types[2] = ValType::Scalar;
        for (id, insts, term) in [(1, Vec::new(), apply), (2, vec![make("f")], call("f"))] {
            g.blocks.push(SsaBlock {
                id,
                params: Vec::new(),
                insts,
                term,
            });
        }
        let mut program = program(vec![
            func("f".to_owned(), 2, vec![make("f")], call("g")),
            g,
            func("start".to_owned(), 2, vec![make("f")], call("f")),
        ]);
        split_closure_cycles(&mut program, &mut vec![Default::default(); 3]);
        finish_cycle_funcs(&mut program);
        separate_closure_entries(&mut program);
        let entry = program
            .closure_cycles
            .entry("f__cycl")
            .expect("`f` is on a cycle")
            .to_owned();
        let summary = analyze_ownership_and_borrowing(&mut program);
        assert!(!summary["f"].borrowed_params.contains(&0));
        assert_eq!(summary[&entry].borrowed_params, BTreeSet::from([0, 1]));
    }
}
