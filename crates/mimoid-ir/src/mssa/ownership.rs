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
    for func in &program.funcs {
        for b in &func.blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::MakeClosure { func: target, .. }
                    | SsaInst::MakeBounceClosure { func: target, .. } => {
                        indirect_targets.insert(target.clone());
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
    let tail_call_graph: BTreeMap<String, BTreeSet<String>> = program
        .funcs
        .iter()
        .map(|f| {
            let callees = f
                .blocks
                .iter()
                .filter_map(|bb| match &bb.term {
                    SsaTerm::TailCall { func, .. } => Some(func.clone()),
                    _ => None,
                })
                .collect();
            (f.name.clone(), callees)
        })
        .collect();
    let immortal_map: BTreeMap<String, BTreeSet<VReg>> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), collect_immortal_vregs(f)))
        .collect();

    // Initialize borrowed_params cleanly from reuse + ABI boundary rules.
    for func in &mut program.funcs {
        if indirect_targets.contains(&func.name) {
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

    let mut borrowed_map: BTreeMap<String, BTreeSet<usize>> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), f.borrowed_params.clone()))
        .collect();

    let reaches = |from: &str, target: &str| -> bool {
        let mut visited = BTreeSet::new();
        let mut stack = vec![from.to_owned()];
        while let Some(cur) = stack.pop() {
            if cur == target {
                return true;
            }
            if visited.insert(cur.clone())
                && let Some(nexts) = tail_call_graph.get(&cur)
            {
                for n in nexts {
                    stack.push(n.clone());
                }
            }
        }
        false
    };

    // Single monotonic fixpoint: escape propagation + non-expanded TailCall ownership transfer.
    let mut changed = true;
    while changed {
        changed = false;
        let mut remove_borrowed: Vec<(String, usize)> = Vec::new();
        for func in &program.funcs {
            let is_ind = indirect_targets.contains(&func.name);
            let is_pub_entry = pub_fns.contains(&func.name);

            if !is_ind && !is_pub_entry && !thunk_abi_targets.contains(&func.name) {
                for &pi in &func.borrowed_params {
                    let Some(&param_vreg) = func.params.get(pi) else {
                        continue;
                    };
                    let aliases = vreg_aliases(&func.blocks, param_vreg);
                    let mut escapes = false;
                    'blocks: for b in &func.blocks {
                        for inst in &b.insts {
                            match inst {
                                SsaInst::AllocCon { fields, .. }
                                | SsaInst::MakeClosure {
                                    captures: fields, ..
                                }
                                | SsaInst::MakeBounceClosure {
                                    captures: fields, ..
                                } => {
                                    if fields.iter().any(|f| aliases.contains(f)) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::AllocReuse { token, fields, .. } => {
                                    if aliases.contains(token)
                                        || fields.iter().any(|f| aliases.contains(f))
                                    {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::DropReuse { src, .. } => {
                                    if aliases.contains(src) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::AllocThunk { captures, .. } => {
                                    if captures.iter().any(|c| aliases.contains(c)) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::StoreField { val, .. } | SsaInst::ExcThrow { val } => {
                                    if aliases.contains(val) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::Call {
                                    func: callee, args, ..
                                } => {
                                    let cb = borrowed_map.get(callee.as_str());
                                    for (ai, a) in args.iter().enumerate() {
                                        if aliases.contains(a)
                                            && cb.is_none_or(|b| !b.contains(&ai))
                                        {
                                            escapes = true;
                                            break 'blocks;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        match &b.term {
                            SsaTerm::Return { val } => {
                                if aliases.contains(val) {
                                    escapes = true;
                                    break 'blocks;
                                }
                            }
                            SsaTerm::TailCall { func: callee, args } => {
                                let cb = borrowed_map.get(callee.as_str());
                                for (ai, a) in args.iter().enumerate() {
                                    if aliases.contains(a) && cb.is_none_or(|b| !b.contains(&ai)) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if escapes {
                        remove_borrowed.push((func.name.clone(), pi));
                    }
                }
            }

            // Non-expanded TailCall cannot drop owned arguments in the caller after the call,
            // so the callee must accept those positions as owned (unless indirect closure target).
            let immortal = immortal_map.get(&func.name);
            let caller_borrowed_vregs: BTreeSet<VReg> = func
                .borrowed_params
                .iter()
                .filter_map(|&pi| func.params.get(pi).copied())
                .collect();
            for bb in &func.blocks {
                if let SsaTerm::TailCall { func: callee, args } = &bb.term {
                    if indirect_targets.contains(callee.as_str()) {
                        continue;
                    }
                    let will_expand = !pub_fns.contains(callee.as_str())
                        && callee != &func.name
                        && !trampoline_candidates.contains(func.name.as_str())
                        && !trampoline_candidates.contains(callee.as_str())
                        && !reaches(callee, &func.name);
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
                        if transfers
                            && ty.is_some_and(is_rc_managed_type)
                            && immortal.is_none_or(|im| !im.contains(&a))
                            && !caller_borrowed_vregs.contains(&a)
                        {
                            remove_borrowed.push((callee.clone(), idx));
                        }
                    }
                }
            }
        }

        for (target_name, idx) in remove_borrowed {
            if let Some(target_fn) = program.funcs.iter_mut().find(|f| f.name == target_name)
                && target_fn.borrowed_params.remove(&idx)
            {
                borrowed_map.insert(target_name, target_fn.borrowed_params.clone());
                changed = true;
            }
        }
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
