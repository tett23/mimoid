use super::*;

/// Name of the function that runs `name` up to its next tail call.
/// `name(args)`: calls `step`, then drops the arguments that `step` borrows.
fn owning_step(step: &SsaFunc, name: &str) -> SsaFunc {
    let n = step.params.len();
    let mut vreg_types: Vec<ValType> = step.params.iter().map(|&p| step.vreg_types[p]).collect();
    vreg_types.push(ValType::HeapPtr);
    let drops = step
        .borrowed_params
        .iter()
        .filter(|&&i| vreg_types[i].may_be_heap_ptr())
        .map(|&src| SsaInst::Drop { src });
    let insts = std::iter::once(SsaInst::Call {
        dst: n,
        func: step.name.clone(),
        args: (0..n).collect(),
    })
    .chain(drops)
    .collect();
    SsaFunc {
        name: name.to_owned(),
        params: (0..n).collect(),
        borrowed_params: BTreeSet::new(),
        num_vregs: n + 1,
        blocks: vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts,
            term: SsaTerm::Return { val: n },
        }],
        vreg_types,
        ..step.clone()
    }
}

pub(super) fn step_name(name: &str) -> String {
    format!("{name}__1tramp_step")
}

pub fn lower_trampolines(
    program: &mut SsaProgram,
    target: TargetTriple,
    tail_mode: TailCallMode,
    metering_active: bool,
    stats: &mut OptimizationStats,
) {
    let mut fn_syms = SymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        fn_syms.intern(&f.name);
    }
    let fn_count = fn_syms.len();
    let mut participants = BitSet::with_bits(fn_count);

    for f in &program.funcs {
        let mut is_seed = f.name.ends_with("__1cps")
            || f.name.starts_with("__tramp_k_")
            || program.closure_cycles.contains(&f.name)
            || program.closure_cycles.is_apply_trampoline(&f.name);
        if !is_seed {
            let keep_native_tail_apply =
                target.is_native() && !metering_active && !is_raw_val_type(f.ret_type);
            for bb in &f.blocks {
                match &bb.term {
                    SsaTerm::TailApplyClosure { .. } if !keep_native_tail_apply => {
                        is_seed = true;
                        break;
                    }
                    SsaTerm::TailCall { args, .. }
                        if is_unoptimizable_tail_call(args.len(), target, tail_mode) =>
                    {
                        is_seed = true;
                        break;
                    }
                    _ => {}
                }
            }
        }
        if is_seed && let Some(id) = fn_syms.get(&f.name) {
            participants.insert(id.as_usize());
        }
    }

    if participants.is_empty() {
        return;
    }

    // Forward propagate through TailCall targets, plus any TailCall SCC containing a participant.
    loop {
        let mut added = false;
        for f in &program.funcs {
            let Some(fid) = fn_syms.get(&f.name) else {
                continue;
            };
            if !participants.contains(fid.as_usize()) {
                continue;
            }
            for bb in &f.blocks {
                if let SsaTerm::TailCall { func: callee, .. } = &bb.term
                    && let Some(cid) = fn_syms.get(callee)
                    && participants.insert(cid.as_usize())
                {
                    added = true;
                }
            }
        }
        // If a function outside `participants` tail-calls a participant AND is reachable from a participant
        // via normal TailCall propagation above, it's already covered. Still check mutual cycles:
        if !added {
            break;
        }
    }

    let mut needed_apply_arities: BTreeSet<usize> = BTreeSet::new();
    let mut step_funcs: Vec<SsaFunc> = Vec::new();
    let slot = program.closure_cycles.bounce_slot;
    let mut names: BTreeSet<String> = program
        .funcs
        .iter()
        .flat_map(|f| [f.name.clone(), step_name(&f.name)])
        .collect();
    // The shared cell gives its references to the function that it calls. A step that borrows is
    // called through a function that drops what the step borrowed (ADR 0264).
    let mut owning_steps: BTreeMap<String, String> = BTreeMap::new();
    let has_exc = program_has_exceptions(program);

    let all_borrowed: Vec<BTreeSet<usize>> = program
        .funcs
        .iter()
        .map(|f| f.borrowed_params.clone())
        .collect();

    for f in &mut program.funcs {
        let is_participant = fn_syms
            .get(&f.name)
            .is_some_and(|id| participants.contains(id.as_usize()));
        if !is_participant {
            // Non-participant tail-calling a participant calls the driver wrapper cleanly.
            let mut extra_vregs = f.num_vregs;
            for bb in &mut f.blocks {
                if let SsaTerm::TailCall { func: callee, args } = &bb.term
                    && let Some(cid) = fn_syms.get(callee)
                    && participants.contains(cid.as_usize())
                {
                    let dst = extra_vregs;
                    extra_vregs += 1;
                    let callee = callee.clone();
                    let args = args.clone();
                    bb.insts.push(SsaInst::Call {
                        dst,
                        func: callee,
                        args,
                    });
                    bb.term = SsaTerm::Return { val: dst };
                }
            }
            f.num_vregs = extra_vregs;
            continue;
        }

        let step_func = step_name(&f.name);
        let mut step = f.clone();
        step.name = step_func.clone();
        step.is_pub = false;
        step.returns_bounce = true;
        step.step_func = None;
        step.ret_type = ValType::HeapPtr;
        step.purity = if f.purity > Purity::PartialPure {
            f.purity
        } else {
            Purity::PartialPure
        };

        let borrowed_vregs: BTreeSet<VReg> = f
            .borrowed_params
            .iter()
            .filter_map(|&pi| f.params.get(pi).copied())
            .collect();

        for bb in &mut step.blocks {
            match std::mem::replace(&mut bb.term, SsaTerm::Trap) {
                SsaTerm::Return { val } => {
                    let stored = if is_raw_val_type(f.ret_type) {
                        let b = step.num_vregs;
                        step.num_vregs += 1;
                        if f.ret_type == ValType::Float64 {
                            bb.insts.push(SsaInst::BoxF64 { dst: b, src: val });
                        } else {
                            bb.insts.push(SsaInst::BoxInt { dst: b, src: val });
                        }
                        b
                    } else {
                        val
                    };
                    let dst = step.num_vregs;
                    step.num_vregs += 1;
                    bb.insts.push(SsaInst::AllocCon {
                        dst,
                        tag: TAG_TRAMP_DONE,
                        fields: vec![stored],
                        is_local: false,
                    });
                    bb.term = SsaTerm::Return { val: dst };
                }
                SsaTerm::TailCall { func: callee, args }
                    if program.closure_cycles.is_direct(&callee)
                        && !is_unoptimizable_tail_call(args.len(), target, tail_mode) =>
                {
                    // The step owns its parameters, so it can take over this frame.
                    bb.term = SsaTerm::TailCall {
                        func: step_name(&callee),
                        args,
                    };
                }
                SsaTerm::TailCall { func: callee, args } => {
                    if let Some(cid) = fn_syms.get(&callee)
                        && participants.contains(cid.as_usize())
                    {
                        let callee_borrowed = &all_borrowed[cid.as_usize()];
                        let any_owned_arg: BTreeSet<VReg> = args
                            .iter()
                            .enumerate()
                            .filter(|(idx, _)| !callee_borrowed.contains(idx))
                            .map(|(_, &a)| a)
                            .collect();
                        let mut seen_in_cap = BTreeSet::new();
                        for (idx, &a) in args.iter().enumerate() {
                            let need_dup = if !callee_borrowed.contains(&idx) {
                                !slot
                            } else {
                                borrowed_vregs.contains(&a)
                                    || any_owned_arg.contains(&a)
                                    || !seen_in_cap.insert(a)
                            };
                            if need_dup
                                && step
                                    .vreg_types
                                    .get(a)
                                    .copied()
                                    .is_none_or(ValType::may_be_heap_ptr)
                            {
                                bb.insts.push(SsaInst::Dup { src: a });
                            }
                        }
                        let more = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::MakeBounceClosure {
                            dst: more,
                            func: if slot && !callee_borrowed.is_empty() {
                                let step = step_name(&callee);
                                owning_steps
                                    .entry(step)
                                    .or_insert_with_key(|step| {
                                        fresh_name(&mut names, &format!("{step}__own"))
                                    })
                                    .clone()
                            } else {
                                step_name(&callee)
                            },
                            captures: args,
                        });
                        bb.term = SsaTerm::Return { val: more };
                    } else {
                        let res = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::Call {
                            dst: res,
                            func: callee,
                            args,
                        });
                        let stored = if is_raw_val_type(f.ret_type) {
                            let b = step.num_vregs;
                            step.num_vregs += 1;
                            if f.ret_type == ValType::Float64 {
                                bb.insts.push(SsaInst::BoxF64 { dst: b, src: res });
                            } else {
                                bb.insts.push(SsaInst::BoxInt { dst: b, src: res });
                            }
                            b
                        } else {
                            res
                        };
                        let done = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::AllocCon {
                            dst: done,
                            tag: TAG_TRAMP_DONE,
                            fields: vec![stored],
                            is_local: false,
                        });
                        bb.term = SsaTerm::Return { val: done };
                    }
                }
                SsaTerm::TailApplyClosure { closure, args } => {
                    if args.is_empty() {
                        let done = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::AllocCon {
                            dst: done,
                            tag: TAG_TRAMP_DONE,
                            fields: vec![closure],
                            is_local: false,
                        });
                        bb.term = SsaTerm::Return { val: done };
                    } else {
                        let arity = args.len();
                        needed_apply_arities.insert(arity);
                        let mut captures = Vec::with_capacity(1 + arity);
                        captures.push(closure);
                        captures.extend(args);
                        let mut seen_in_cap = BTreeSet::new();
                        for &c in &captures {
                            if (borrowed_vregs.contains(&c) || !seen_in_cap.insert(c))
                                && step
                                    .vreg_types
                                    .get(c)
                                    .copied()
                                    .is_none_or(ValType::may_be_heap_ptr)
                            {
                                bb.insts.push(SsaInst::Dup { src: c });
                            }
                        }
                        let more = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::MakeBounceClosure {
                            dst: more,
                            func: format!("__tramp_apply_step_{arity}"),
                            captures,
                        });
                        bb.term = SsaTerm::Return { val: more };
                    }
                }
                other => {
                    bb.term = other;
                }
            }
        }
        step.vreg_types.resize(step.num_vregs, ValType::Unknown);
        step_funcs.push(step);

        // Replace original function with the trampoline driver loop returning unwrapped values.
        let orig_params = f.params.clone();
        let orig_param_types: Vec<ValType> = orig_params
            .iter()
            .map(|r| f.vreg_types.get(*r).copied().unwrap_or(ValType::Unknown))
            .collect();
        let mut next_vreg = orig_params.iter().copied().max().map_or(0, |m| m + 1);
        let init_b = next_vreg;
        let loop_b = next_vreg + 1;
        let tag_v = next_vreg + 2;
        let more_tag_v = next_vreg + 3;
        let is_more_v = next_vreg + 4;
        let next_b = next_vreg + 5;
        let res_v = next_vreg + 6;
        next_vreg += 7;

        let next_step_bb = if has_exc { 4 } else { 1 };
        let bb0 = SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![SsaInst::Call {
                dst: init_b,
                func: step_func.clone(),
                args: orig_params,
            }],
            term: SsaTerm::Br {
                target: 1,
                args: vec![init_b],
            },
        };
        let bb1 = if has_exc {
            let exc_v = next_vreg;
            next_vreg += 1;
            SsaBlock {
                id: 1,
                params: vec![loop_b],
                insts: vec![SsaInst::ExcCheck { dst: exc_v }],
                term: SsaTerm::CondBr {
                    cond: exc_v,
                    then_target: 5,
                    then_args: Vec::new(),
                    else_target: next_step_bb,
                    else_args: Vec::new(),
                },
            }
        } else {
            SsaBlock {
                id: 1,
                params: vec![loop_b],
                insts: vec![
                    SsaInst::LoadTag {
                        dst: tag_v,
                        src: loop_b,
                    },
                    SsaInst::ConstInt {
                        dst: more_tag_v,
                        val: i64::from(TAG_TRAMP_MORE),
                    },
                    SsaInst::BinOp {
                        dst: is_more_v,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: tag_v,
                        rhs: more_tag_v,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: is_more_v,
                    then_target: 2,
                    then_args: Vec::new(),
                    else_target: 3,
                    else_args: Vec::new(),
                },
            }
        };
        let bb2 = SsaBlock {
            id: 2,
            params: Vec::new(),
            insts: vec![SsaInst::ApplyBounce {
                dst: next_b,
                bounce: loop_b,
            }]
            .into_iter()
            .chain((!slot).then_some(SsaInst::Drop { src: loop_b }))
            .collect(),
            term: SsaTerm::Br {
                target: 1,
                args: vec![next_b],
            },
        };
        let mut bb3_insts = vec![SsaInst::LoadField {
            dst: res_v,
            src: loop_b,
            index: 0,
        }];
        if !slot {
            bb3_insts.push(SsaInst::Drop { src: loop_b });
        }
        let mut unboxed_res_opt: Option<VReg> = None;
        let bb3_ret = if is_raw_val_type(f.ret_type) {
            let u = next_vreg;
            next_vreg += 1;
            unboxed_res_opt = Some(u);
            if f.ret_type == ValType::Float64 {
                bb3_insts.push(SsaInst::UnboxF64 { dst: u, src: res_v });
            } else {
                bb3_insts.push(SsaInst::UnboxInt { dst: u, src: res_v });
            }
            // The box was moved out of the finished cell and is not returned (ADR 0238).
            bb3_insts.push(SsaInst::Drop { src: res_v });
            u
        } else {
            res_v
        };
        let bb3 = SsaBlock {
            id: 3,
            params: Vec::new(),
            insts: bb3_insts,
            term: SsaTerm::Return { val: bb3_ret },
        };

        f.borrowed_params = BTreeSet::new();
        f.returns_bounce = false;
        f.step_func = Some(step_func);
        let mut un_zero_opt: Option<(VReg, ValType)> = None;
        if has_exc {
            let un_zero = next_vreg;
            next_vreg += 1;
            let (zero_inst, zero_ty) = if f.ret_type == ValType::Float64 {
                (
                    SsaInst::ConstFloat {
                        dst: un_zero,
                        bits: 0,
                    },
                    ValType::Float64,
                )
            } else {
                (
                    SsaInst::ConstInt {
                        dst: un_zero,
                        val: 0,
                    },
                    ValType::Scalar,
                )
            };
            un_zero_opt = Some((un_zero, zero_ty));
            // The step that threw returned a finished cell with a placeholder. Dropping the cell
            // does not drop its field, which moves out on the normal path (ADR 0238).
            let placeholder = next_vreg;
            next_vreg += 1;
            let mut bb5_insts = vec![
                SsaInst::LoadField {
                    dst: placeholder,
                    src: loop_b,
                    index: 0,
                },
                SsaInst::Drop { src: loop_b },
                SsaInst::Drop { src: placeholder },
                zero_inst,
            ];
            if slot {
                bb5_insts.remove(1);
            }
            let bb5_ret = if is_raw_val_type(f.ret_type) {
                un_zero
            } else {
                let boxed_zero = next_vreg;
                next_vreg += 1;
                bb5_insts.push(SsaInst::BoxInt {
                    dst: boxed_zero,
                    src: un_zero,
                });
                boxed_zero
            };
            let bb4 = SsaBlock {
                id: 4,
                params: Vec::new(),
                insts: vec![
                    SsaInst::LoadTag {
                        dst: tag_v,
                        src: loop_b,
                    },
                    SsaInst::ConstInt {
                        dst: more_tag_v,
                        val: i64::from(TAG_TRAMP_MORE),
                    },
                    SsaInst::BinOp {
                        dst: is_more_v,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: tag_v,
                        rhs: more_tag_v,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: is_more_v,
                    then_target: 2,
                    then_args: Vec::new(),
                    else_target: 3,
                    else_args: Vec::new(),
                },
            };
            let bb5 = SsaBlock {
                id: 5,
                params: Vec::new(),
                insts: bb5_insts,
                term: SsaTerm::Return { val: bb5_ret },
            };
            f.blocks = vec![bb0, bb1, bb2, bb3, bb4, bb5];
        } else {
            f.blocks = vec![bb0, bb1, bb2, bb3];
        }
        f.num_vregs = next_vreg;
        f.vreg_types = vec![ValType::Unknown; next_vreg];
        for (idx, r) in f.params.iter().enumerate() {
            if *r < f.vreg_types.len() {
                f.vreg_types[*r] = orig_param_types
                    .get(idx)
                    .copied()
                    .unwrap_or(ValType::Unknown);
            }
        }
        f.vreg_types[init_b] = ValType::HeapPtr;
        f.vreg_types[loop_b] = ValType::HeapPtr;
        f.vreg_types[next_b] = ValType::HeapPtr;
        f.vreg_types[res_v] = ValType::Unknown;
        if let Some(u) = unboxed_res_opt {
            f.vreg_types[u] = f.ret_type;
        }
        if let Some((uz, zty)) = un_zero_opt {
            f.vreg_types[uz] = zty;
        }
        stats.rc_drops_emitted += f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter(|i| matches!(i, SsaInst::Drop { .. }))
            .count();
        stats.trampolines_lowered += 1;
    }

    let owning: Vec<SsaFunc> = step_funcs
        .iter()
        .filter_map(|f| Some(owning_step(f, owning_steps.get(&f.name)?)))
        .collect();
    program.funcs.extend(step_funcs);
    program.funcs.extend(owning);
    use_cycle_entries(program);

    for arity in needed_apply_arities {
        let params: Vec<VReg> = (0..=arity).collect();
        let arg_vregs: Vec<VReg> = (1..=arity).collect();
        let mut next_vreg = 1 + arity;
        let flags_v = next_vreg;
        let neg1_v = next_vreg + 1;
        let is_step_v = next_vreg + 2;
        let oneshot_thresh = next_vreg + 3;
        let is_oneshot = next_vreg + 4;
        next_vreg += 5;

        let bb0 = SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![
                SsaInst::ClosureFlags {
                    dst: flags_v,
                    closure: 0,
                },
                SsaInst::ConstInt {
                    dst: neg1_v,
                    val: -1,
                },
                SsaInst::BinOp {
                    dst: is_step_v,
                    op: PrimOp::Gt,
                    kind: IntKind::Unresolved,
                    lhs: flags_v,
                    rhs: neg1_v,
                },
            ],
            term: SsaTerm::CondBr {
                cond: is_step_v,
                then_target: 1,
                then_args: Vec::new(),
                else_target: 2,
                else_args: Vec::new(),
            },
        };

        let step_res = next_vreg;
        next_vreg += 1;
        let bb1 = SsaBlock {
            id: 1,
            params: Vec::new(),
            insts: vec![
                SsaInst::ApplyClosureStep {
                    dst: step_res,
                    closure: 0,
                    args: arg_vregs.clone(),
                },
                SsaInst::ConstInt {
                    dst: oneshot_thresh,
                    val: 0x4000_0000,
                },
                SsaInst::BinOp {
                    dst: is_oneshot,
                    op: PrimOp::Ge,
                    kind: IntKind::Unresolved,
                    lhs: flags_v,
                    rhs: oneshot_thresh,
                },
            ],
            term: SsaTerm::CondBr {
                cond: is_oneshot,
                then_target: 3,
                then_args: Vec::new(),
                else_target: 4,
                else_args: Vec::new(),
            },
        };

        let val_res = next_vreg;
        let done_res = next_vreg + 1;
        next_vreg += 2;
        let bb2 = SsaBlock {
            id: 2,
            params: Vec::new(),
            insts: vec![
                SsaInst::ApplyClosure {
                    dst: val_res,
                    closure: 0,
                    args: arg_vregs,
                },
                SsaInst::AllocCon {
                    dst: done_res,
                    tag: TAG_TRAMP_DONE,
                    fields: vec![val_res],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: done_res },
        };

        let bb3 = SsaBlock {
            id: 3,
            params: Vec::new(),
            insts: Vec::new(),
            term: SsaTerm::Return { val: step_res },
        };

        let bb4 = SsaBlock {
            id: 4,
            params: Vec::new(),
            insts: Vec::new(),
            term: SsaTerm::Return { val: step_res },
        };

        let (mut bb1, mut bb2) = (bb1, bb2);
        if slot {
            // The shared cell gave its references to this function.
            let drops = || (0..=arity).map(|src| SsaInst::Drop { src });
            bb1.insts.extend(drops());
            let done = bb2.insts.pop();
            bb2.insts.extend(drops());
            bb2.insts.extend(done);
        }
        let mut vt = vec![ValType::Unknown; next_vreg];
        if !vt.is_empty() {
            vt[0] = ValType::HeapPtr;
        }
        vt[flags_v] = ValType::Scalar;
        vt[neg1_v] = ValType::Scalar;
        vt[is_step_v] = ValType::Scalar;
        vt[oneshot_thresh] = ValType::Scalar;
        vt[is_oneshot] = ValType::Scalar;
        vt[step_res] = ValType::HeapPtr;
        vt[done_res] = ValType::HeapPtr;
        program.funcs.push(SsaFunc {
            name: format!("__tramp_apply_step_{arity}"),
            is_pub: false,
            params,
            borrowed_params: (0..arity).collect(),
            unique_params: BTreeSet::new(),
            returns_bounce: true,
            step_func: None,
            blocks: vec![bb0, bb1, bb2, bb3, bb4],
            num_vregs: next_vreg,
            vreg_types: vt,
            ret_type: ValType::HeapPtr,
            purity: Purity::PartialPure,
        });
    }

    let empty_seeds = BTreeMap::new();
    let _ = infer_vreg_types_impl(program, &empty_seeds, stats, false);
    debug_assert!(
        verify_uniform_representation(program).is_ok(),
        "ADR 0053/0067 mSSA verification failed after trampolines: {:?}",
        verify_uniform_representation(program)
    );
}

pub(super) fn collect_live_vregs(func: &SsaFunc) -> Vec<bool> {
    let n = func.num_vregs;
    let mut live = vec![false; n];
    let mark = |live: &mut [bool], v: VReg| {
        if v < live.len() {
            live[v] = true;
        }
    };
    for &p in &func.params {
        mark(&mut live, p);
    }
    for bb in &func.blocks {
        for &p in &bb.params {
            mark(&mut live, p);
        }
        for inst in &bb.insts {
            if let Some(d) = inst_dst(inst) {
                mark(&mut live, d);
            }
            for_each_inst_input(inst, |u| {
                mark(&mut live, u);
            });
        }
        for u in term_inputs(&bb.term) {
            mark(&mut live, u);
        }
    }
    live
}
