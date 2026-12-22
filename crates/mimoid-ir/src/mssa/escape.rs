use super::*;

pub(super) fn compute_escaped_vregs_into(
    func: &SsaFunc,
    func_index_by_name: &SymTable,
    non_escaping_params: &[BitSet],
    escaped_out: &mut BitSet,
) {
    escaped_out.clear();
    escaped_out.ensure_bits(func.num_vregs);
    let idom = compute_idom_rpo(func);

    // Seed escaping uses from terminators and non-propagating instructions.
    for bb in &func.blocks {
        match &bb.term {
            SsaTerm::Return { val } => {
                escaped_out.insert(*val);
            }
            SsaTerm::TailCall { args, .. } => {
                for &a in args {
                    escaped_out.insert(a);
                }
            }
            SsaTerm::TailApplyClosure { closure, args } => {
                escaped_out.insert(*closure);
                for &a in args {
                    escaped_out.insert(a);
                }
            }
            SsaTerm::Br { target, args } => {
                if dominates(&idom, *target, bb.id) {
                    for &a in args {
                        escaped_out.insert(a);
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
                if dominates(&idom, *then_target, bb.id) {
                    for &a in then_args {
                        escaped_out.insert(a);
                    }
                }
                if dominates(&idom, *else_target, bb.id) {
                    for &a in else_args {
                        escaped_out.insert(a);
                    }
                }
            }
            SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => {}
        }

        for inst in &bb.insts {
            match inst {
                SsaInst::StoreField { val, .. } => {
                    escaped_out.insert(*val);
                }
                SsaInst::UnOp { op, arg, .. } if *op == PrimOp::RefNew => {
                    escaped_out.insert(*arg);
                }
                SsaInst::BinOp { op, lhs, rhs, .. } => match op {
                    PrimOp::RefSet | PrimOp::ArrayNew => {
                        escaped_out.insert(*rhs);
                    }
                    PrimOp::Append => {
                        escaped_out.insert(*lhs);
                        escaped_out.insert(*rhs);
                    }
                    _ => {}
                },
                SsaInst::TriOp { op, arg2, .. } if *op == PrimOp::ArraySet => {
                    escaped_out.insert(*arg2);
                }
                SsaInst::Call {
                    func: callee, args, ..
                } => {
                    let non_esc = func_index_by_name
                        .get(callee)
                        .and_then(|id| non_escaping_params.get(id.0 as usize));
                    for (idx, &a) in args.iter().enumerate() {
                        if !non_esc.is_some_and(|s| s.contains(idx)) {
                            escaped_out.insert(a);
                        }
                    }
                }
                SsaInst::ApplyClosure { closure, args, .. }
                | SsaInst::ApplyClosureStep { closure, args, .. } => {
                    escaped_out.insert(*closure);
                    for &a in args {
                        escaped_out.insert(a);
                    }
                }
                SsaInst::ApplyBounce { bounce, .. } => {
                    escaped_out.insert(*bounce);
                }
                SsaInst::Builtin { args, .. } | SsaInst::HostCall { args, .. } => {
                    for &a in args {
                        escaped_out.insert(a);
                    }
                }
                SsaInst::ExcThrow { val } => {
                    escaped_out.insert(*val);
                }
                SsaInst::MakeImmortal { obj } => {
                    escaped_out.insert(*obj);
                }
                SsaInst::DropReuse { src, .. } => {
                    escaped_out.insert(*src);
                }
                _ => {}
            }
        }
    }

    // Propagate escape backwards through constructors, closures, copies, forces, selects, and block args.
    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            match &bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(t_bb) = func.blocks.get(*target) {
                        for (pi, &p) in t_bb.params.iter().enumerate() {
                            if escaped_out.contains(p)
                                && let Some(&a) = args.get(pi)
                                && escaped_out.insert(a)
                            {
                                changed = true;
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
                        if let Some(t_bb) = func.blocks.get(*target) {
                            for (pi, &p) in t_bb.params.iter().enumerate() {
                                if escaped_out.contains(p)
                                    && let Some(&a) = args.get(pi)
                                    && escaped_out.insert(a)
                                {
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }

            for inst in &bb.insts {
                match inst {
                    SsaInst::AllocCon { dst, fields, .. }
                    | SsaInst::AllocReuse { dst, fields, .. } => {
                        if escaped_out.contains(*dst) {
                            for &f in fields {
                                if escaped_out.insert(f) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    SsaInst::MakeClosure { dst, captures, .. }
                    | SsaInst::MakeBounceClosure { dst, captures, .. }
                    | SsaInst::AllocThunk { dst, captures, .. } => {
                        if escaped_out.contains(*dst) {
                            for &c in captures {
                                if escaped_out.insert(c) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    SsaInst::Copy { dst, src } | SsaInst::Force { dst, src } => {
                        if escaped_out.contains(*dst) && escaped_out.insert(*src) {
                            changed = true;
                        }
                    }
                    SsaInst::LoadField { dst, src, .. }
                        if func
                            .vreg_types
                            .get(*dst)
                            .is_none_or(|t| t.may_be_heap_ptr()) =>
                    {
                        if escaped_out.contains(*dst) && escaped_out.insert(*src) {
                            changed = true;
                        }
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if escaped_out.contains(*dst) => {
                        if escaped_out.insert(*then_val) {
                            changed = true;
                        }
                        if escaped_out.insert(*else_val) {
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Conservative inter-procedural non-escape summary + intra-procedural stack/local `AllocCon` (ADR 0092).
pub fn analyze_local_allocs(program: &mut SsaProgram, stats: &mut OptimizationStats) {
    let mut func_index_by_name = SymTable::with_capacity(program.funcs.len());
    let mut non_escaping_params: Vec<BitSet> = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let id = func_index_by_name.intern(&f.name).0 as usize;
        if id == non_escaping_params.len() {
            let mut bs = BitSet::with_bits(f.params.len());
            for idx in 0..f.params.len() {
                bs.insert(idx);
            }
            non_escaping_params.push(bs);
        } else {
            let bs = &mut non_escaping_params[id];
            bs.clear();
            bs.ensure_bits(f.params.len());
            for idx in 0..f.params.len() {
                bs.insert(idx);
            }
        }
    }

    let mut escaped = BitSet::new();
    loop {
        let mut shrunk = false;
        for func in &program.funcs {
            compute_escaped_vregs_into(
                func,
                &func_index_by_name,
                &non_escaping_params,
                &mut escaped,
            );
            if let Some(id) = func_index_by_name.get(&func.name)
                && let Some(set) = non_escaping_params.get_mut(id.0 as usize)
            {
                for (idx, &p) in func.params.iter().enumerate() {
                    if set.contains(idx) && escaped.contains(p) {
                        set.remove(idx);
                        shrunk = true;
                    }
                }
            }
        }
        if !shrunk {
            break;
        }
    }

    let mut local_regs = BitSet::new();
    for func in &mut program.funcs {
        compute_escaped_vregs_into(
            func,
            &func_index_by_name,
            &non_escaping_params,
            &mut escaped,
        );

        let immortal = collect_immortal_vregs(func);
        let borrowed_vregs: BTreeSet<VReg> = func
            .borrowed_params
            .iter()
            .filter_map(|&pi| func.params.get(pi).copied())
            .collect();
        let vreg_types = &func.vreg_types;
        let mut local_con_owned_fields: BTreeMap<VReg, Vec<VReg>> = BTreeMap::new();
        local_regs.clear();
        local_regs.ensure_bits(func.num_vregs);
        for bb in &mut func.blocks {
            for inst in &mut bb.insts {
                if let SsaInst::AllocCon {
                    dst,
                    fields,
                    is_local,
                    ..
                } = inst
                    && !escaped.contains(*dst)
                {
                    *is_local = true;
                    local_regs.insert(*dst);
                    stats.local_allocs += 1;
                    let owned_fields: Vec<VReg> = fields
                        .iter()
                        .copied()
                        .filter(|f| {
                            matches!(
                                vreg_types.get(*f).copied(),
                                Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
                            ) && !borrowed_vregs.contains(f)
                                && !immortal.contains(f)
                        })
                        .collect();
                    if !owned_fields.is_empty() {
                        local_con_owned_fields.insert(*dst, owned_fields);
                    }
                }
            }
        }
        if !local_regs.is_empty() {
            // Propagate local_regs through Copy so Dup/Drop on copies are also omitted.
            let mut cp_changed = true;
            while cp_changed {
                cp_changed = false;
                for bb in &func.blocks {
                    for inst in &bb.insts {
                        match inst {
                            SsaInst::Copy { dst, src }
                                if local_regs.contains(*src) && local_regs.insert(*dst) =>
                            {
                                if let Some(fs) = local_con_owned_fields.get(src).cloned() {
                                    local_con_owned_fields.insert(*dst, fs);
                                }
                                cp_changed = true;
                            }
                            SsaInst::LoadField { dst, src, .. }
                                if local_regs.contains(*src)
                                    && !escaped.contains(*dst)
                                    && local_regs.insert(*dst) =>
                            {
                                cp_changed = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
            for bb in &mut func.blocks {
                let mut new_insts = Vec::with_capacity(bb.insts.len());
                for inst in bb.insts.drain(..) {
                    match &inst {
                        SsaInst::Dup { src } if local_regs.contains(*src) => {}
                        SsaInst::Drop { src } if local_regs.contains(*src) => {
                            if let Some(fields) = local_con_owned_fields.get(src) {
                                for &f in fields {
                                    new_insts.push(SsaInst::Drop { src: f });
                                }
                            }
                        }
                        _ => new_insts.push(inst),
                    }
                }
                bb.insts = new_insts;
            }
        }
    }
}
