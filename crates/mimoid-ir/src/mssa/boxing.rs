use super::*;

pub(super) fn find_host_effect<'a>(
    host_effects: &'a [CoreHostEffect],
    eff: Option<&str>,
    op: &str,
) -> Option<&'a CoreHostEffect> {
    if let Some(e) = eff
        && let Some(found) = host_effects
            .iter()
            .find(|h| h.eff.as_deref() == Some(e) && h.op == op)
    {
        return Some(found);
    }
    host_effects.iter().find(|h| h.op == op)
}

pub(super) fn is_unoptimizable_tail_call(
    arg_count: usize,
    target: TargetTriple,
    tail_mode: TailCallMode,
) -> bool {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => tail_mode == TailCallMode::PlainCall,
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu => arg_count > 8,
        TargetTriple::X86_64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxMusl => arg_count > 6,
        TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => arg_count > 4,
    }
}

pub(super) const fn is_raw_val_type(ty: ValType) -> bool {
    matches!(
        ty,
        ValType::Scalar | ValType::Float64 | ValType::Simd128 | ValType::Simd256
    )
}

pub(super) const fn is_int_cmp_prim(op: PrimOp) -> bool {
    matches!(
        op,
        PrimOp::Eq
            | PrimOp::Ne
            | PrimOp::Lt
            | PrimOp::Le
            | PrimOp::Gt
            | PrimOp::Ge
            | PrimOp::ULt
            | PrimOp::ULe
            | PrimOp::UGt
            | PrimOp::UGe
    )
}

pub(super) const fn is_smallint_binop_types(
    op: PrimOp,
    lhs_ty: ValType,
    rhs_ty: ValType,
    dst_ty: ValType,
) -> bool {
    matches!(
        op,
        PrimOp::Add
            | PrimOp::Sub
            | PrimOp::Mul
            | PrimOp::Eq
            | PrimOp::Ne
            | PrimOp::Lt
            | PrimOp::Le
            | PrimOp::Gt
            | PrimOp::Ge
    ) && (matches!(lhs_ty, ValType::SmallInt)
        || matches!(rhs_ty, ValType::SmallInt)
        || matches!(dst_ty, ValType::SmallInt))
}

pub(super) fn ensure_uniform_vreg(
    v: VReg,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    out_insts: &mut Vec<SsaInst>,
) -> VReg {
    let ty = vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    match ty {
        ValType::Scalar => {
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Unknown);
            out_insts.push(SsaInst::BoxInt { dst, src: v });
            dst
        }
        ValType::Float64 => {
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Unknown);
            out_insts.push(SsaInst::BoxF64 { dst, src: v });
            dst
        }
        _ => v,
    }
}

pub(super) fn ensure_raw_vreg(
    v: VReg,
    expected: ValType,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    out_insts: &mut Vec<SsaInst>,
) -> VReg {
    let ty = vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    if ty == expected {
        return v;
    }
    match expected {
        ValType::Scalar => {
            if ty == ValType::Float64 {
                return v;
            }
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Scalar);
            if ty == ValType::TaggedImm63 {
                out_insts.push(SsaInst::UntagImm63 { dst, src: v });
            } else {
                out_insts.push(SsaInst::UnboxInt { dst, src: v });
            }
            dst
        }
        ValType::Float64 => {
            if ty == ValType::Scalar {
                return v;
            }
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Float64);
            out_insts.push(SsaInst::UnboxF64 { dst, src: v });
            dst
        }
        _ => v,
    }
}

pub(super) fn ensure_decode_bits_vreg(
    v: VReg,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    out_insts: &mut Vec<SsaInst>,
) -> VReg {
    let ty = vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    if is_raw_val_type(ty) {
        return v;
    }
    let dst = *num_vregs;
    *num_vregs += 1;
    vreg_types.push(ValType::Scalar);
    if ty == ValType::TaggedImm63 {
        out_insts.push(SsaInst::UntagImm63 { dst, src: v });
    } else {
        out_insts.push(SsaInst::DecodeBits { dst, src: v });
    }
    dst
}

#[inline]
pub(super) const fn fits_signed_i63(val: i64) -> bool {
    ((val << 1) >> 1) == val
}

/// Promotes `BoxInt` of 63-bit constants and statically bounded signed 63-bit integers
/// to branchless `ConstTaggedInt` / `TagImm63` with `ValType::TaggedImm63` (root ADR 0149 I4).
pub(super) fn promote_i63_box_ints(func: &mut SsaFunc) {
    let n = func.num_vregs;
    let mut const_i64: Vec<Option<i64>> = vec![None; n];
    let mut proven_i63: Vec<bool> = vec![false; n];

    // Forward fixed-point over blocks.
    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::ConstInt { dst, val } => {
                        if *dst < n && const_i64[*dst] != Some(*val) {
                            const_i64[*dst] = Some(*val);
                            changed = true;
                        }
                        if *dst < n && fits_signed_i63(*val) && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::ConstBool { dst, .. }
                    | SsaInst::LoadTag { dst, .. }
                    | SsaInst::ClosureFlags { dst, .. }
                    | SsaInst::ExcCheck { dst } => {
                        if *dst < n && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::UnOp {
                        dst,
                        op:
                            PrimOp::StrLen | PrimOp::ArrayLen | PrimOp::BytesLen | PrimOp::ExactIsSmall,
                        ..
                    } => {
                        if *dst < n && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::BinOp { dst, op, .. }
                        if is_int_cmp_prim(*op)
                            || matches!(
                                op,
                                PrimOp::FEq
                                    | PrimOp::FNe
                                    | PrimOp::FLt
                                    | PrimOp::FLe
                                    | PrimOp::FGt
                                    | PrimOp::FGe
                                    | PrimOp::StrEq
                                    | PrimOp::StrByteAt
                                    | PrimOp::BytesGet
                                    | PrimOp::BytesGetU32
                            ) =>
                    {
                        if *dst < n && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::Copy { dst, src } => {
                        if *dst < n && *src < n {
                            if const_i64[*src].is_some() && const_i64[*dst].is_none() {
                                const_i64[*dst] = const_i64[*src];
                                changed = true;
                            }
                            if proven_i63[*src] && !proven_i63[*dst] {
                                proven_i63[*dst] = true;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if *dst < n
                        && *then_val < n
                        && *else_val < n
                        && proven_i63[*then_val]
                        && proven_i63[*else_val]
                        && !proven_i63[*dst] =>
                    {
                        proven_i63[*dst] = true;
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
    }

    for bb in &mut func.blocks {
        for inst in &mut bb.insts {
            match inst {
                SsaInst::BoxInt { dst, src } => {
                    let d = *dst;
                    let s = *src;
                    if let Some(c) = const_i64.get(s).copied().flatten()
                        && fits_signed_i63(c)
                    {
                        *inst = SsaInst::ConstTaggedInt {
                            dst: d,
                            raw_bits: (c << 1) | 1,
                        };
                        if let Some(slot) = func.vreg_types.get_mut(d) {
                            *slot = ValType::TaggedImm63;
                        }
                    } else if proven_i63.get(s).copied().unwrap_or(false) {
                        *inst = SsaInst::TagImm63 { dst: d, src: s };
                        if let Some(slot) = func.vreg_types.get_mut(d) {
                            *slot = ValType::TaggedImm63;
                        }
                    }
                }
                SsaInst::DecodeBits { dst, src } | SsaInst::UnboxInt { dst, src }
                    if func.vreg_types.get(*src).copied() == Some(ValType::TaggedImm63) =>
                {
                    *inst = SsaInst::UntagImm63 {
                        dst: *dst,
                        src: *src,
                    };
                }
                _ => {}
            }
        }
    }
}

pub(super) fn build_closure_wrapper(
    wrap_name: String,
    target_name: &str,
    param_types: &[ValType],
    ret_type: ValType,
    purity: Purity,
) -> SsaFunc {
    let arity = param_types.len();
    let mut params = Vec::with_capacity(arity);
    let mut vreg_types = Vec::with_capacity(arity * 2 + 2);
    for i in 0..arity {
        params.push(i);
        vreg_types.push(ValType::Unknown);
    }
    let mut next_vreg = arity;
    let mut insts = Vec::new();
    let mut call_args = Vec::with_capacity(arity);
    for (i, &pty) in param_types.iter().enumerate() {
        let arg = match pty {
            ValType::Scalar => {
                let u = next_vreg;
                next_vreg += 1;
                vreg_types.push(ValType::Scalar);
                insts.push(SsaInst::UnboxInt { dst: u, src: i });
                u
            }
            ValType::Float64 => {
                let u = next_vreg;
                next_vreg += 1;
                vreg_types.push(ValType::Float64);
                insts.push(SsaInst::UnboxF64 { dst: u, src: i });
                u
            }
            _ => i,
        };
        call_args.push(arg);
    }
    let term = if matches!(ret_type, ValType::Scalar | ValType::Float64) {
        let call_dst = next_vreg;
        next_vreg += 1;
        vreg_types.push(ret_type);
        insts.push(SsaInst::Call {
            dst: call_dst,
            func: target_name.to_owned(),
            args: call_args,
        });
        let b = next_vreg;
        next_vreg += 1;
        vreg_types.push(ValType::Unknown);
        if ret_type == ValType::Scalar {
            insts.push(SsaInst::BoxInt {
                dst: b,
                src: call_dst,
            });
        } else {
            insts.push(SsaInst::BoxF64 {
                dst: b,
                src: call_dst,
            });
        }
        SsaTerm::Return { val: b }
    } else {
        SsaTerm::TailCall {
            func: target_name.to_owned(),
            args: call_args,
        }
    };
    SsaFunc {
        name: wrap_name,
        is_pub: false,
        params,
        borrowed_params: (0..arity).collect(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts,
            term,
        }],
        num_vregs: next_vreg,
        vreg_types,
        ret_type: ValType::Unknown,
        purity,
    }
}

/// Ends a block of a `Float64` function by returning the uniform result `src` of a call that was
/// in tail position. With exceptions, a thrown exception leaves a tagged zero in `src`, which must
/// not be read as a boxed `Float64`, so the check comes before the conversion (ADR 0238).
pub(super) fn return_unboxed_float(
    src: VReg,
    has_exc: bool,
    num_blocks: usize,
    new_blocks: &mut Vec<SsaBlock>,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    insts: &mut Vec<SsaInst>,
) -> SsaTerm {
    let mut fresh = |ty: ValType| {
        *num_vregs += 1;
        vreg_types.push(ty);
        *num_vregs - 1
    };
    let result = fresh(ValType::Float64);
    let unbox = SsaInst::UnboxF64 { dst: result, src };
    let ret = SsaTerm::Return { val: result };
    if !has_exc {
        insts.push(unbox);
        return ret;
    }
    let thrown = fresh(ValType::Scalar);
    let zero = fresh(ValType::Float64);
    insts.push(SsaInst::ExcCheck { dst: thrown });
    let exc_bb = num_blocks + new_blocks.len();
    new_blocks.push(SsaBlock {
        id: exc_bb,
        params: Vec::new(),
        insts: vec![SsaInst::ConstFloat { dst: zero, bits: 0 }],
        term: SsaTerm::Return { val: zero },
    });
    new_blocks.push(SsaBlock {
        id: exc_bb + 1,
        params: Vec::new(),
        insts: vec![unbox],
        term: ret,
    });
    SsaTerm::CondBr {
        cond: thrown,
        then_target: exc_bb,
        then_args: Vec::new(),
        else_target: exc_bb + 1,
        else_args: Vec::new(),
    }
}

/// Inserts `BoxInt`, `BoxF64`, `UnboxInt`, `UnboxF64`, `DecodeBits`, `ConstTaggedInt`,
/// `TagImm63`, and `UntagImm63` per ADR 0053, ADR 0067, and root ADR 0149.
pub fn insert_uniform_boxing(
    program: &mut SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    stats: &mut OptimizationStats,
) {
    let ctor_layouts = analyze_closed_ctor_fields_per_fn_with_seeds(program, alloc_ctor_fields);
    insert_uniform_boxing_with_layouts(program, alloc_ctor_fields, &ctor_layouts, stats);
}

/// Inserts uniform boxing and tagged-immediate ops reusing precomputed `ctor_layouts` (root ADR 0149 I2).
pub fn insert_uniform_boxing_with_layouts(
    program: &mut SsaProgram,
    _alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    ctor_layouts: &[CtorFieldLayoutMap],
    stats: &mut OptimizationStats,
) {
    let mut fn_sigs: BTreeMap<String, (Vec<ValType>, ValType, Purity)> = BTreeMap::new();
    for f in &program.funcs {
        let ptypes: Vec<ValType> = f
            .params
            .iter()
            .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
            .collect();
        fn_sigs.insert(f.name.clone(), (ptypes, f.ret_type, f.purity));
    }

    let mut existing_names: BTreeSet<String> =
        program.funcs.iter().map(|f| f.name.clone()).collect();
    let mut wrapper_names: BTreeMap<String, String> = BTreeMap::new();
    let mut new_wrappers: Vec<SsaFunc> = Vec::new();
    let has_exc = program_has_exceptions(program);

    for (fi, f) in program.funcs.iter_mut().enumerate() {
        let ctor_layout = &ctor_layouts[fi];
        let fn_ret_type = f.ret_type;
        let mut vreg_types = f.vreg_types.clone();
        if vreg_types.len() < f.num_vregs {
            vreg_types.resize(f.num_vregs, ValType::Unknown);
        }
        let mut num_vregs = f.num_vregs;

        let bb_param_types: Vec<Vec<ValType>> = f
            .blocks
            .iter()
            .map(|bb| {
                bb.params
                    .iter()
                    .map(|&p| vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
                    .collect()
            })
            .collect();

        let num_blocks = f.blocks.len();
        let mut unwind_blocks: Vec<SsaBlock> = Vec::new();
        for bb in &mut f.blocks {
            let old_insts = std::mem::take(&mut bb.insts);
            let mut new_insts = Vec::with_capacity(old_insts.len());

            for mut inst in old_insts {
                match &mut inst {
                    SsaInst::Dup { src } | SsaInst::Drop { src } => {
                        let ty = vreg_types.get(*src).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(ty) {
                            continue;
                        }
                    }
                    SsaInst::Force { dst, src } => {
                        let ty = vreg_types.get(*src).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(ty) {
                            let d = *dst;
                            let s = *src;
                            new_insts.push(SsaInst::Copy { dst: d, src: s });
                            continue;
                        }
                    }
                    SsaInst::ThunkYield {
                        child, cont_func, ..
                    } => {
                        *child = ensure_uniform_vreg(
                            *child,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        // `__mimoid_force` calls the continuation through the thunk ABI, so it
                        // must take and return uniform values like an `AllocThunk` target
                        // (root ADR 0160).
                        if let Some((ptypes, rtype, purity)) = fn_sigs.get(cont_func).cloned()
                            && (ptypes.iter().any(|t| is_raw_val_type(*t))
                                || is_raw_val_type(rtype))
                        {
                            let wrap_name = wrapper_names
                                .entry(cont_func.clone())
                                .or_insert_with(|| {
                                    let base = format!("__mimoid_thunk_wrap_{cont_func}");
                                    let mut cand = base.clone();
                                    let mut idx = 0usize;
                                    while existing_names.contains(&cand) {
                                        idx += 1;
                                        cand = format!("{base}_{idx}");
                                    }
                                    existing_names.insert(cand.clone());
                                    new_wrappers.push(build_closure_wrapper(
                                        cand.clone(),
                                        cont_func,
                                        &ptypes,
                                        rtype,
                                        purity,
                                    ));
                                    cand
                                })
                                .clone();
                            *cont_func = wrap_name;
                        }
                    }
                    SsaInst::AllocCon { tag, fields, .. }
                    | SsaInst::AllocReuse { tag, fields, .. } => {
                        let field_kinds = ctor_layout.get(tag);
                        for (idx, field) in fields.iter_mut().enumerate() {
                            match field_kinds.and_then(|k| k.get(idx)) {
                                Some(ClosedCtorFieldKind::RawScalar) => {
                                    *field = ensure_raw_vreg(
                                        *field,
                                        ValType::Scalar,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                                Some(ClosedCtorFieldKind::Exact(ValType::Float64)) => {
                                    *field = ensure_raw_vreg(
                                        *field,
                                        ValType::Float64,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                                _ => {
                                    *field = ensure_uniform_vreg(
                                        *field,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                            }
                        }
                    }
                    SsaInst::StoreField { val, .. } => {
                        *val = ensure_uniform_vreg(
                            *val,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::UnOp { dst, op, arg } => {
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        let arg_ty = vreg_types.get(*arg).copied().unwrap_or(ValType::Unknown);
                        match op {
                            PrimOp::ExactIsSmall | PrimOp::ExactSmallVal => {}
                            PrimOp::ExactFromSmall => {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::Neg => {
                                if arg_ty != ValType::SmallInt && dst_ty != ValType::SmallInt {
                                    *arg = ensure_raw_vreg(
                                        *arg,
                                        ValType::Scalar,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                            }
                            PrimOp::FNeg
                            | PrimOp::FSqrt
                            | PrimOp::FAbs
                            | PrimOp::FloatToInt
                            | PrimOp::FRound32
                            | PrimOp::FloatToBits => {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Float64,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::BitNot
                            | PrimOp::IntToFloat
                            | PrimOp::BitsToFloat
                            | PrimOp::CharToStr
                            | PrimOp::IntToStr
                            | PrimOp::BytesNew
                            | PrimOp::ExactNew => {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::RefNew => {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::StrLen
                            | PrimOp::ArrayLen
                            | PrimOp::BytesLen
                            | PrimOp::RefGet => {}
                            _ => {}
                        }
                    }
                    SsaInst::BinOp { dst, op, lhs, rhs } => {
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        let lhs_ty = vreg_types.get(*lhs).copied().unwrap_or(ValType::Unknown);
                        let rhs_ty = vreg_types.get(*rhs).copied().unwrap_or(ValType::Unknown);
                        if is_smallint_binop_types(*op, lhs_ty, rhs_ty, dst_ty) {
                            // SmallInt ops take uniform (SmallInt / Unknown) operands directly.
                        } else if is_int_cmp_prim(*op) {
                            *lhs = ensure_decode_bits_vreg(
                                *lhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_decode_bits_vreg(
                                *rhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if matches!(
                            op,
                            PrimOp::FAdd
                                | PrimOp::FSub
                                | PrimOp::FMul
                                | PrimOp::FDiv
                                | PrimOp::FEq
                                | PrimOp::FNe
                                | PrimOp::FLt
                                | PrimOp::FLe
                                | PrimOp::FGt
                                | PrimOp::FGe
                        ) {
                            *lhs = ensure_raw_vreg(
                                *lhs,
                                ValType::Float64,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_raw_vreg(
                                *rhs,
                                ValType::Float64,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if matches!(op, PrimOp::Append | PrimOp::StrEq) {
                            // Pointer operands.
                        } else if matches!(
                            op,
                            PrimOp::StrByteAt
                                | PrimOp::ArrayGet
                                | PrimOp::BytesGet
                                | PrimOp::BytesGetU32
                                | PrimOp::ExactWord
                                | PrimOp::ExactToStr
                        ) {
                            *rhs = ensure_raw_vreg(
                                *rhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if *op == PrimOp::RefSet {
                            *rhs = ensure_uniform_vreg(
                                *rhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if *op == PrimOp::ArrayNew {
                            *lhs = ensure_raw_vreg(
                                *lhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_uniform_vreg(
                                *rhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else {
                            *lhs = ensure_raw_vreg(
                                *lhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_raw_vreg(
                                *rhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    SsaInst::BytesCopy {
                        dst_off,
                        src_off,
                        len,
                        ..
                    } => {
                        *dst_off = ensure_raw_vreg(
                            *dst_off,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *src_off = ensure_raw_vreg(
                            *src_off,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *len = ensure_raw_vreg(
                            *len,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::BytesFill {
                        off, len, byte_val, ..
                    } => {
                        *off = ensure_raw_vreg(
                            *off,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *len = ensure_raw_vreg(
                            *len,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *byte_val = ensure_raw_vreg(
                            *byte_val,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::TriOp { op, arg1, arg2, .. } => {
                        *arg1 = ensure_raw_vreg(
                            *arg1,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        match op {
                            PrimOp::ArraySet => {
                                *arg2 = ensure_uniform_vreg(
                                    *arg2,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::StrSlice
                            | PrimOp::BytesSet
                            | PrimOp::BytesSetU32
                            | PrimOp::ExactSetWord
                            | PrimOp::ExactFinish => {
                                *arg2 = ensure_raw_vreg(
                                    *arg2,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            _ => {}
                        }
                    }
                    SsaInst::Select {
                        dst,
                        cond,
                        then_val,
                        else_val,
                    } => {
                        *cond = ensure_raw_vreg(
                            *cond,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(dst_ty) {
                            *then_val = ensure_raw_vreg(
                                *then_val,
                                dst_ty,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *else_val = ensure_raw_vreg(
                                *else_val,
                                dst_ty,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else {
                            *then_val = ensure_uniform_vreg(
                                *then_val,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *else_val = ensure_uniform_vreg(
                                *else_val,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    SsaInst::ExcThrow { val } => {
                        *val = ensure_uniform_vreg(
                            *val,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::Call { func, args, .. } => {
                        if let Some((ptypes, _, _)) = fn_sigs.get(func) {
                            for (i, arg) in args.iter_mut().enumerate() {
                                let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                                if is_raw_val_type(pty) {
                                    *arg = ensure_raw_vreg(
                                        *arg,
                                        pty,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                } else {
                                    *arg = ensure_uniform_vreg(
                                        *arg,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                            }
                        } else {
                            for arg in args.iter_mut() {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    SsaInst::MakeClosure { func, captures, .. }
                    | SsaInst::AllocThunk { func, captures, .. } => {
                        for cap in captures.iter_mut() {
                            *cap = ensure_uniform_vreg(
                                *cap,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                        if let Some((ptypes, rtype, purity)) = fn_sigs.get(func).cloned()
                            && (ptypes.iter().any(|t| is_raw_val_type(*t))
                                || is_raw_val_type(rtype))
                        {
                            let wrap_name = wrapper_names
                                .entry(func.clone())
                                .or_insert_with(|| {
                                    let base = if func.starts_with("__mimoid_thunk_") {
                                        format!("__mimoid_thunk_wrap_{func}")
                                    } else {
                                        format!("__wrap_{func}")
                                    };
                                    let mut cand = base.clone();
                                    let mut idx = 0usize;
                                    while existing_names.contains(&cand) {
                                        idx += 1;
                                        cand = format!("{base}_{idx}");
                                    }
                                    existing_names.insert(cand.clone());
                                    new_wrappers.push(build_closure_wrapper(
                                        cand.clone(),
                                        func,
                                        &ptypes,
                                        rtype,
                                        purity,
                                    ));
                                    cand
                                })
                                .clone();
                            *func = wrap_name;
                        }
                    }
                    SsaInst::ApplyClosure { args, .. } => {
                        for arg in args.iter_mut() {
                            *arg = ensure_uniform_vreg(
                                *arg,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    SsaInst::Builtin { name, args, .. } => {
                        if name == "List.range" {
                            for arg in args.iter_mut() {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    SsaInst::HostCall {
                        args, arg_types, ..
                    } => {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let ty = arg_types.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(ty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    SsaInst::SimdSplat { elem, scalar, .. } => {
                        let raw = if *elem == SimdElem::F64 {
                            ValType::Float64
                        } else {
                            ValType::Scalar
                        };
                        *scalar = ensure_raw_vreg(
                            *scalar,
                            raw,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::SimdLoad { index, .. } | SsaInst::SimdStore { index, .. } => {
                        *index = ensure_raw_vreg(
                            *index,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::Copy { dst, src } => {
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(dst_ty) {
                            *src = ensure_raw_vreg(
                                *src,
                                dst_ty,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else {
                            *src = ensure_uniform_vreg(
                                *src,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    _ => {}
                }
                new_insts.push(inst);
            }

            match &mut bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(ptypes) = bb_param_types.get(*target) {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                }
                SsaTerm::CondBr {
                    cond,
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                } => {
                    *cond = ensure_raw_vreg(
                        *cond,
                        ValType::Scalar,
                        &mut vreg_types,
                        &mut num_vregs,
                        &mut new_insts,
                    );
                    if let Some(ptypes) = bb_param_types.get(*then_target) {
                        for (i, arg) in then_args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    if let Some(ptypes) = bb_param_types.get(*else_target) {
                        for (i, arg) in else_args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                }
                SsaTerm::TailCall { func, args } => {
                    let callee_ret = if let Some((ptypes, rtype, _)) = fn_sigs.get(func) {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                        *rtype
                    } else {
                        for arg in args.iter_mut() {
                            *arg = ensure_uniform_vreg(
                                *arg,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                        ValType::Unknown
                    };
                    if is_raw_val_type(fn_ret_type) != is_raw_val_type(callee_ret) {
                        let call_dst = num_vregs;
                        num_vregs += 1;
                        vreg_types.push(callee_ret);
                        let call_func = std::mem::take(func);
                        let call_args = std::mem::take(args);
                        new_insts.push(SsaInst::Call {
                            dst: call_dst,
                            func: call_func,
                            args: call_args,
                        });
                        if fn_ret_type == ValType::Float64 {
                            bb.term = return_unboxed_float(
                                call_dst,
                                has_exc,
                                num_blocks,
                                &mut unwind_blocks,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            bb.insts = new_insts;
                            continue;
                        }
                        let ret_val = if is_raw_val_type(fn_ret_type) {
                            ensure_raw_vreg(
                                call_dst,
                                fn_ret_type,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            )
                        } else {
                            ensure_uniform_vreg(
                                call_dst,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            )
                        };
                        bb.term = SsaTerm::Return { val: ret_val };
                    }
                }
                SsaTerm::TailApplyClosure { closure: _, args } => {
                    for arg in args.iter_mut() {
                        *arg = ensure_uniform_vreg(
                            *arg,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                }
                SsaTerm::Return { val } => {
                    if is_raw_val_type(fn_ret_type) {
                        *val = ensure_raw_vreg(
                            *val,
                            fn_ret_type,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    } else {
                        *val = ensure_uniform_vreg(
                            *val,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                }
                SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => {}
            }

            bb.insts = new_insts;
        }

        f.blocks.extend(unwind_blocks);
        f.num_vregs = num_vregs;
        f.vreg_types = vreg_types;
        promote_i63_box_ints(f);
    }

    program.funcs.extend(new_wrappers);
    for (func, wrap) in &wrapper_names {
        if let Some(&o) = program.thunk_origins.get(func) {
            program.thunk_origins.insert(wrap.clone(), o);
        }
    }

    stats.scalar_vregs = 0;
    stats.heap_ptr_vregs = 0;
    stats.small_int_vregs = 0;
    stats.unknown_vregs = 0;
    for func in &program.funcs {
        let live_vregs = collect_live_vregs(func);
        for (v, ty) in func.vreg_types.iter().enumerate() {
            if !live_vregs.get(v).copied().unwrap_or(false) {
                continue;
            }
            match ty {
                ValType::Scalar
                | ValType::Float64
                | ValType::TaggedImm63
                | ValType::Simd128
                | ValType::Simd256 => stats.scalar_vregs += 1,
                ValType::HeapPtr | ValType::HostOpaque | ValType::Bytes => {
                    stats.heap_ptr_vregs += 1
                }
                ValType::SmallInt => stats.small_int_vregs += 1,
                ValType::Unknown => stats.unknown_vregs += 1,
            }
        }
    }
}

/// Verifies ADR 0053 I3 and ADR 0067 I3/I4: raw/uniform representation discipline on mSSA.
pub fn verify_uniform_representation(program: &SsaProgram) -> Result<(), String> {
    let mut fn_sigs: BTreeMap<&str, (Vec<ValType>, ValType)> = BTreeMap::new();
    for f in &program.funcs {
        let ptypes: Vec<ValType> = f
            .params
            .iter()
            .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
            .collect();
        fn_sigs.insert(f.name.as_str(), (ptypes, f.ret_type));
    }

    for f in &program.funcs {
        let ty_of =
            |v: VReg| -> ValType { f.vreg_types.get(v).copied().unwrap_or(ValType::Unknown) };
        let is_tramp_helper = f.name.starts_with("__tramp_");
        let reachable = compute_reachable_blocks(&f.blocks);
        for (bi, bb) in f.blocks.iter().enumerate() {
            if !reachable[bi] {
                continue;
            }
            for inst in &bb.insts {
                match inst {
                    SsaInst::BoxInt { dst, src } => {
                        if ty_of(*src) != ValType::Scalar || is_raw_val_type(ty_of(*dst)) {
                            return Err(format!("{}: invalid BoxInt types", f.name));
                        }
                    }
                    SsaInst::BoxF64 { dst, src } => {
                        if ty_of(*src) != ValType::Float64 || is_raw_val_type(ty_of(*dst)) {
                            return Err(format!("{}: invalid BoxF64 types", f.name));
                        }
                    }
                    SsaInst::UnboxInt { dst, src } | SsaInst::DecodeBits { dst, src } => {
                        if is_raw_val_type(ty_of(*src)) || ty_of(*dst) != ValType::Scalar {
                            return Err(format!("{}: invalid UnboxInt/DecodeBits types", f.name));
                        }
                    }
                    SsaInst::UnboxF64 { dst, src } => {
                        if is_raw_val_type(ty_of(*src)) || ty_of(*dst) != ValType::Float64 {
                            return Err(format!("{}: invalid UnboxF64 types", f.name));
                        }
                    }
                    SsaInst::ConstTaggedInt { dst, raw_bits } => {
                        if ty_of(*dst) != ValType::TaggedImm63 || (*raw_bits & 1) != 1 {
                            return Err(format!("{}: invalid ConstTaggedInt", f.name));
                        }
                    }
                    SsaInst::TagImm63 { dst, src } => {
                        if ty_of(*src) != ValType::Scalar || ty_of(*dst) != ValType::TaggedImm63 {
                            return Err(format!("{}: invalid TagImm63 types", f.name));
                        }
                    }
                    SsaInst::UntagImm63 { dst, src } => {
                        if is_raw_val_type(ty_of(*src)) || ty_of(*dst) != ValType::Scalar {
                            return Err(format!("{}: invalid UntagImm63 types", f.name));
                        }
                    }
                    SsaInst::SimdSplat { dst, width, .. }
                    | SsaInst::SimdIota { dst, width, .. }
                    | SsaInst::SimdLoad { dst, width, .. }
                    | SsaInst::SimdBinOp { dst, width, .. } => {
                        let expected = match width {
                            SimdWidth::W128 => ValType::Simd128,
                            SimdWidth::W256 => ValType::Simd256,
                        };
                        if ty_of(*dst) != expected {
                            return Err(format!("{}: invalid Simd dst type", f.name));
                        }
                        let operands_ok = match inst {
                            SsaInst::SimdSplat { elem, scalar, .. } => {
                                ty_of(*scalar)
                                    == if *elem == SimdElem::F64 {
                                        ValType::Float64
                                    } else {
                                        ValType::Scalar
                                    }
                            }
                            SsaInst::SimdLoad { index, .. } => ty_of(*index) == ValType::Scalar,
                            SsaInst::SimdBinOp { lhs, rhs, .. } => {
                                ty_of(*lhs) == expected && ty_of(*rhs) == expected
                            }
                            _ => true,
                        };
                        if !operands_ok {
                            return Err(format!("{}: invalid Simd operand type", f.name));
                        }
                    }
                    SsaInst::SimdStore {
                        width, index, val, ..
                    } => {
                        let expected = match width {
                            SimdWidth::W128 => ValType::Simd128,
                            SimdWidth::W256 => ValType::Simd256,
                        };
                        if ty_of(*index) != ValType::Scalar || ty_of(*val) != expected {
                            return Err(format!("{}: invalid SimdStore operand type", f.name));
                        }
                    }
                    SsaInst::SimdReduce { dst, elem, vec, .. }
                    | SsaInst::SimdExtractLane { dst, elem, vec, .. } => {
                        if !matches!(ty_of(*vec), ValType::Simd128 | ValType::Simd256) {
                            return Err(format!(
                                "{}: SimdReduce/ExtractLane requires Simd vec",
                                f.name
                            ));
                        }
                        let expected_dst = match elem {
                            SimdElem::F64 => ValType::Float64,
                            _ => ValType::Scalar,
                        };
                        if ty_of(*dst) != expected_dst {
                            return Err(format!(
                                "{}: invalid SimdReduce/ExtractLane dst type",
                                f.name
                            ));
                        }
                    }
                    SsaInst::UnOp { dst, op, arg } => {
                        let aty = ty_of(*arg);
                        let dty = ty_of(*dst);
                        match op {
                            PrimOp::ExactIsSmall | PrimOp::ExactSmallVal => {
                                if is_raw_val_type(aty) || dty != ValType::Scalar {
                                    return Err(format!(
                                        "{}: ExactIsSmall/ExactSmallVal requires uniform arg and Scalar dst",
                                        f.name
                                    ));
                                }
                            }
                            PrimOp::ExactFromSmall => {
                                if aty != ValType::Scalar || dty != ValType::SmallInt {
                                    return Err(format!(
                                        "{}: ExactFromSmall requires Scalar arg and SmallInt dst",
                                        f.name
                                    ));
                                }
                            }
                            PrimOp::Neg => {
                                if dty == ValType::SmallInt {
                                    if is_raw_val_type(aty) {
                                        return Err(format!(
                                            "{}: SmallInt Neg received raw arg",
                                            f.name
                                        ));
                                    }
                                } else if !is_raw_val_type(aty) {
                                    return Err(format!(
                                        "{}: Scalar Neg received uniform arg",
                                        f.name
                                    ));
                                }
                            }
                            PrimOp::RefNew if is_raw_val_type(aty) => {
                                return Err(format!("{}: RefNew received raw arg", f.name));
                            }
                            _ => {}
                        }
                    }
                    SsaInst::BinOp { dst, op, lhs, rhs } => {
                        let lty = ty_of(*lhs);
                        let rty = ty_of(*rhs);
                        let dty = ty_of(*dst);
                        if is_smallint_binop_types(*op, lty, rty, dty) {
                            if is_raw_val_type(lty) || is_raw_val_type(rty) {
                                return Err(format!(
                                    "{}: SmallInt BinOp {op:?} received raw arg",
                                    f.name
                                ));
                            }
                        } else if is_int_cmp_prim(*op) {
                            if !is_raw_val_type(lty) || !is_raw_val_type(rty) {
                                return Err(format!(
                                    "{}: int comparison {op:?} received uniform arg",
                                    f.name
                                ));
                            }
                        } else if *op == PrimOp::RefSet {
                            if is_raw_val_type(rty) {
                                return Err(format!("{}: RefSet received raw val", f.name));
                            }
                        } else if *op == PrimOp::ArrayNew
                            && (lty != ValType::Scalar || is_raw_val_type(rty))
                        {
                            return Err(format!("{}: ArrayNew type mismatch", f.name));
                        }
                    }
                    SsaInst::TriOp {
                        op: PrimOp::ArraySet,
                        arg1,
                        arg2,
                        ..
                    } => {
                        if ty_of(*arg1) != ValType::Scalar || is_raw_val_type(ty_of(*arg2)) {
                            return Err(format!("{}: ArraySet type mismatch", f.name));
                        }
                    }
                    SsaInst::ExcThrow { val } => {
                        if is_raw_val_type(ty_of(*val)) {
                            return Err(format!("{}: ExcThrow received raw val", f.name));
                        }
                    }
                    SsaInst::MakeClosure { captures, .. }
                    | SsaInst::AllocThunk { captures, .. } => {
                        if captures.iter().any(|c| is_raw_val_type(ty_of(*c))) {
                            return Err(format!("{}: closure/thunk received raw capture", f.name));
                        }
                    }
                    SsaInst::ThunkYield {
                        thunk_self, child, ..
                    } => {
                        if is_raw_val_type(ty_of(*thunk_self)) || is_raw_val_type(ty_of(*child)) {
                            return Err(format!("{}: ThunkYield received raw operand", f.name));
                        }
                    }
                    SsaInst::ApplyClosure { args, .. } => {
                        if args.iter().any(|a| is_raw_val_type(ty_of(*a))) {
                            return Err(format!("{}: ApplyClosure received raw arg", f.name));
                        }
                    }
                    SsaInst::Dup { src } | SsaInst::Drop { src } => {
                        if is_raw_val_type(ty_of(*src)) {
                            return Err(format!("{}: Dup/Drop on raw vreg", f.name));
                        }
                    }
                    SsaInst::Call {
                        func: callee, args, ..
                    } if !is_tramp_helper => {
                        if let Some((ptypes, _)) = fn_sigs.get(callee.as_str()) {
                            for (i, a) in args.iter().enumerate() {
                                let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                                if is_raw_val_type(pty) != is_raw_val_type(ty_of(*a)) {
                                    return Err(format!(
                                        "{}: Call to {callee} arg {i} mismatch",
                                        f.name
                                    ));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if !is_tramp_helper {
                match &bb.term {
                    SsaTerm::CondBr { cond, .. } => {
                        if ty_of(*cond) != ValType::Scalar {
                            return Err(format!("{}: CondBr cond is not Scalar", f.name));
                        }
                    }
                    SsaTerm::TailApplyClosure { args, .. } => {
                        if args.iter().any(|a| is_raw_val_type(ty_of(*a))) {
                            return Err(format!("{}: TailApplyClosure received raw arg", f.name));
                        }
                    }
                    SsaTerm::Return { val }
                        if is_raw_val_type(f.ret_type) != is_raw_val_type(ty_of(*val)) =>
                    {
                        return Err(format!("{}: Return type mismatch", f.name));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
