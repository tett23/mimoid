use super::*;

fn is_pure_prefix_inst(inst: &SsaInst, self_vreg: VReg) -> bool {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::Copy { .. } => true,
        SsaInst::LoadField { src, .. } => *src == self_vreg,
        _ => false,
    }
}

/// Whether `vreg` was read from the thunk's own captures, which keep it alive until the
/// continuation has run. A child built in the prefix would be dropped right after the yield.
fn is_captured_value(prefix: &[SsaInst], self_vreg: VReg, vreg: VReg) -> bool {
    let mut cur = vreg;
    for inst in prefix.iter().rev() {
        match inst {
            SsaInst::Copy { dst, src } if *dst == cur => cur = *src,
            SsaInst::LoadField { dst, src, .. } if *dst == cur => return *src == self_vreg,
            _ if inst_dst(inst) == Some(cur) => return false,
            _ => {}
        }
    }
    false
}

fn find_leading_force(func: &SsaFunc) -> Option<(usize, VReg, VReg)> {
    if func.params.len() != 1 || func.blocks.is_empty() {
        return None;
    }
    let self_vreg = func.params[0];
    let entry = &func.blocks[0];
    for (idx, inst) in entry.insts.iter().enumerate() {
        if let SsaInst::Force { dst, src } = inst {
            if *src == self_vreg {
                return None;
            }
            return is_captured_value(&entry.insts[..idx], self_vreg, *src)
                .then_some((idx, *dst, *src));
        }
        if !is_pure_prefix_inst(inst, self_vreg) {
            return None;
        }
    }
    None
}

fn collect_used_vregs(insts: &[SsaInst], term: &SsaTerm, blocks: &[SsaBlock]) -> BTreeSet<VReg> {
    let mut used = BTreeSet::new();
    for inst in insts {
        for_each_inst_input(inst, |r| {
            used.insert(r);
        });
    }
    for r in term_inputs(term) {
        used.insert(r);
    }
    for bb in blocks {
        for inst in &bb.insts {
            for_each_inst_input(inst, |r| {
                used.insert(r);
            });
        }
        for r in term_inputs(&bb.term) {
            used.insert(r);
        }
    }
    used
}

fn prune_unused_prefix(prefix: &[SsaInst], initial_used: &BTreeSet<VReg>) -> Vec<SsaInst> {
    let mut used = initial_used.clone();
    let mut kept_rev = Vec::with_capacity(prefix.len());
    for inst in prefix.iter().rev() {
        if let Some(dst) = inst_dst(inst)
            && used.contains(&dst)
        {
            for_each_inst_input(inst, |r| {
                used.insert(r);
            });
            kept_rev.push(inst.clone());
        }
    }
    kept_rev.reverse();
    kept_rev
}

/// Splits thunks whose entry block starts with pure capture loads / constants followed by a
/// single leading `SsaInst::Force(child)` into a `(thunk_fn, cont_fn)` pair (root ADR 0160).
pub(super) fn split_yield_thunks(
    program: &mut SsaProgram,
    alloc_ctor_fields: &mut BTreeMap<(String, VReg), Vec<ValType>>,
) {
    let mut thunk_targets = BTreeSet::new();
    let mut non_thunk_refs = BTreeSet::new();
    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::AllocThunk { func: target, .. } => {
                        thunk_targets.insert(target.clone());
                    }
                    SsaInst::Call { func: target, .. }
                    | SsaInst::MakeClosure { func: target, .. }
                    | SsaInst::MakeBounceClosure { func: target, .. }
                    | SsaInst::ThunkYield {
                        cont_func: target, ..
                    } => {
                        non_thunk_refs.insert(target.clone());
                    }
                    _ => {}
                }
            }
            if let SsaTerm::TailCall { func: target, .. } = &bb.term {
                non_thunk_refs.insert(target.clone());
            }
        }
    }

    let mut existing_names: BTreeSet<String> =
        program.funcs.iter().map(|f| f.name.clone()).collect();
    let mut new_cont_funcs = Vec::new();
    let mut new_ctor_entries = Vec::new();

    for func in &mut program.funcs {
        if func.is_pub || !thunk_targets.contains(&func.name) || non_thunk_refs.contains(&func.name)
        {
            continue;
        }
        let Some((force_idx, force_dst, force_src)) = find_leading_force(func) else {
            continue;
        };

        let base = format!("{}__cont", func.name);
        let mut cont_name = base.clone();
        let mut seq = 0usize;
        while existing_names.contains(&cont_name) {
            seq += 1;
            cont_name = format!("{base}_{seq}");
        }
        existing_names.insert(cont_name.clone());

        let self_vreg = func.params[0];
        let orig_entry = &func.blocks[0];
        let prefix = &orig_entry.insts[..force_idx];
        let suffix = &orig_entry.insts[force_idx + 1..];
        let tail_blocks = &func.blocks[1..];

        // Continuation function: (cur: HeapPtr [borrowed], forced_child: Unknown [owned]) -> uniform.
        let forced_param = func.num_vregs;
        let mut cont_vreg_types = func.vreg_types.clone();
        if cont_vreg_types.len() < func.num_vregs {
            cont_vreg_types.resize(func.num_vregs, ValType::Unknown);
        }
        cont_vreg_types.push(ValType::Unknown);

        let mut cont_used = collect_used_vregs(suffix, &orig_entry.term, tail_blocks);
        // Copy dst -> forced_param uses forced_param, and suffix might reference force_dst.
        cont_used.remove(&force_dst);
        let mut cont_entry_insts = prune_unused_prefix(prefix, &cont_used);
        cont_entry_insts.push(SsaInst::Copy {
            dst: force_dst,
            src: forced_param,
        });
        cont_entry_insts.extend(suffix.iter().cloned());

        let mut cont_blocks = Vec::with_capacity(func.blocks.len());
        cont_blocks.push(SsaBlock {
            id: orig_entry.id,
            params: orig_entry.params.clone(),
            insts: cont_entry_insts,
            term: orig_entry.term.clone(),
        });
        cont_blocks.extend(tail_blocks.iter().cloned());

        let cont_ret_type = if is_raw_val_type(func.ret_type) {
            ValType::Unknown
        } else {
            func.ret_type
        };

        let mut cont_borrowed = BTreeSet::new();
        cont_borrowed.insert(0);

        new_cont_funcs.push(SsaFunc {
            name: cont_name.clone(),
            is_pub: false,
            params: vec![self_vreg, forced_param],
            borrowed_params: cont_borrowed,
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: cont_blocks,
            num_vregs: func.num_vregs + 1,
            vreg_types: cont_vreg_types,
            ret_type: cont_ret_type,
            purity: func.purity,
        });

        for ((fname, vreg), fts) in alloc_ctor_fields.iter() {
            if fname == &func.name {
                new_ctor_entries.push(((cont_name.clone(), *vreg), fts.clone()));
            }
        }

        // Initial thunk function: reload only what computes force_src, yield, return dummy 0.
        let mut thunk_used = BTreeSet::new();
        thunk_used.insert(force_src);
        let mut thunk_entry_insts = prune_unused_prefix(prefix, &thunk_used);
        let zero_vreg = func.num_vregs;
        // `ThunkYield` defines the uniform return value: a tagged `0` on the single-threaded
        // yield path, or the continuation's result on the multi-threaded path (root ADR 0160).
        thunk_entry_insts.push(SsaInst::ThunkYield {
            dst: zero_vreg,
            thunk_self: self_vreg,
            child: force_src,
            cont_func: cont_name,
        });

        if func.vreg_types.len() < func.num_vregs {
            func.vreg_types.resize(func.num_vregs, ValType::Unknown);
        }
        func.vreg_types.push(ValType::Unknown);
        func.num_vregs += 1;
        func.borrowed_params = BTreeSet::from([0]);
        func.unique_params.clear();
        func.returns_bounce = false;
        func.step_func = None;
        func.ret_type = ValType::Unknown;
        func.blocks = vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: thunk_entry_insts,
            term: SsaTerm::Return { val: zero_vreg },
        }];
    }

    for (key, fts) in new_ctor_entries {
        alloc_ctor_fields.insert(key, fts);
    }
    program.funcs.extend(new_cont_funcs);
}
