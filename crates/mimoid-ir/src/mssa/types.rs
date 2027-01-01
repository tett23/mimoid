use super::*;
use crate::exact::{ExactFn, exact_builtin};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedCtorFieldKind {
    Uniform,
    RawScalar,
    Exact(ValType),
}

impl ClosedCtorFieldKind {
    #[must_use]
    pub const fn exact_val_type(self) -> Option<ValType> {
        match self {
            Self::Uniform => None,
            Self::RawScalar => Some(ValType::Scalar),
            Self::Exact(ty) => Some(ty),
        }
    }
}

/// Maps constructor `tag` to per-field representation kind.
pub type CtorFieldLayoutMap = BTreeMap<u32, Vec<ClosedCtorFieldKind>>;

pub(super) fn infer_local_vreg_scalar_map(
    func: &SsaFunc,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> Vec<ValType> {
    let mut types: Vec<ValType> = (0..func.num_vregs)
        .map(|v| func.vreg_types.get(v).copied().unwrap_or(ValType::Unknown))
        .collect();
    for bb in &func.blocks {
        for inst in &bb.insts {
            let inferred = match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::ConstBool { dst, .. }
                | SsaInst::LoadTag { dst, .. }
                | SsaInst::ClosureFlags { dst, .. }
                | SsaInst::DropReuse { dst_token: dst, .. }
                | SsaInst::ExcCheck { dst }
                | SsaInst::UnboxInt { dst, .. }
                | SsaInst::UntagImm63 { dst, .. }
                | SsaInst::DecodeBits { dst, .. } => Some((*dst, ValType::Scalar)),
                SsaInst::ConstTaggedInt { dst, .. } | SsaInst::TagImm63 { dst, .. } => {
                    Some((*dst, ValType::TaggedImm63))
                }
                SsaInst::ConstFloat { dst, .. } | SsaInst::UnboxF64 { dst, .. } => {
                    Some((*dst, ValType::Float64))
                }
                SsaInst::BigIntLit { dst, .. } => Some((*dst, ValType::SmallInt)),
                SsaInst::HostOpaqueLit { dst, .. } => Some((*dst, ValType::HostOpaque)),
                SsaInst::AllocCon { dst, .. }
                | SsaInst::AllocReuse { dst, .. }
                | SsaInst::MakeClosure { dst, .. }
                | SsaInst::MakeBounceClosure { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::CafRef { dst, .. }
                | SsaInst::ConstStr { dst, .. } => Some((*dst, ValType::HeapPtr)),
                SsaInst::Copy { dst, src } => {
                    Some((*dst, types.get(*src).copied().unwrap_or(ValType::Unknown)))
                }
                SsaInst::LoadField { dst, src, index } => alloc_ctor_fields
                    .get(&(func.name.clone(), *src))
                    .and_then(|fts| fts.get(*index).copied())
                    .filter(|t| *t != ValType::Unknown)
                    .map(|t| (*dst, t)),
                SsaInst::UnOp { dst, op, arg, .. } => {
                    let aty = types.get(*arg).copied().unwrap_or(ValType::Unknown);
                    let ty = match op {
                        PrimOp::CharToStr
                        | PrimOp::IntToStr
                        | PrimOp::RefNew
                        | PrimOp::ArrayUnshare
                        | PrimOp::ExactNew => ValType::HeapPtr,
                        PrimOp::BytesNew => ValType::Bytes,
                        PrimOp::RefGet => ValType::Unknown,
                        PrimOp::FNeg
                        | PrimOp::FSqrt
                        | PrimOp::FAbs
                        | PrimOp::IntToFloat
                        | PrimOp::FRound32
                        | PrimOp::BitsToFloat => ValType::Float64,
                        PrimOp::ExactFromSmall => ValType::SmallInt,
                        PrimOp::BitNot
                        | PrimOp::FloatToInt
                        | PrimOp::FloatToBits
                        | PrimOp::StrLen
                        | PrimOp::ArrayLen
                        | PrimOp::BytesLen
                        | PrimOp::ExactIsSmall
                        | PrimOp::ExactSmallVal
                        | PrimOp::ClosureArity
                        | PrimOp::ExactLen
                        | PrimOp::ExactNeg
                        | PrimOp::ExactIsNull
                        | PrimOp::ExactFailed => ValType::Scalar,
                        _ if aty == ValType::SmallInt || func.ret_type == ValType::SmallInt => {
                            ValType::SmallInt
                        }
                        _ => ValType::Scalar,
                    };
                    Some((*dst, ty))
                }
                SsaInst::BinOp {
                    dst, op, lhs, rhs, ..
                } => {
                    let lty = types.get(*lhs).copied().unwrap_or(ValType::Unknown);
                    let rty = types.get(*rhs).copied().unwrap_or(ValType::Unknown);
                    let ty = if matches!(op, PrimOp::Append | PrimOp::ArrayNew | PrimOp::ExactToStr)
                    {
                        ValType::HeapPtr
                    } else if *op == PrimOp::ArrayGet {
                        ValType::Unknown
                    } else if matches!(
                        op,
                        PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv
                    ) {
                        ValType::Float64
                    } else if lty == ValType::SmallInt || rty == ValType::SmallInt {
                        if matches!(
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
                                | PrimOp::StrEq
                                | PrimOp::BitAnd
                                | PrimOp::BitOr
                                | PrimOp::BitXor
                                | PrimOp::Shl
                                | PrimOp::AShr
                                | PrimOp::LShr
                                | PrimOp::UDiv
                                | PrimOp::UMod
                                | PrimOp::StrByteAt
                                | PrimOp::RefSet
                                | PrimOp::BytesGet
                                | PrimOp::BytesGetU32
                                | PrimOp::UMulHi
                                | PrimOp::ExactWord
                        ) {
                            ValType::Scalar
                        } else {
                            ValType::SmallInt
                        }
                    } else {
                        ValType::Scalar
                    };
                    Some((*dst, ty))
                }
                _ => None,
            };
            if let Some((dst, ty)) = inferred
                && dst < types.len()
                && types[dst] == ValType::Unknown
                && ty != ValType::Unknown
            {
                types[dst] = ty;
            }
        }
    }
    types
}

/// Analyzes closed monomorphic constructors whose fields never escape external boundaries.
pub fn analyze_closed_ctor_fields(program: &SsaProgram) -> CtorFieldLayoutMap {
    analyze_closed_ctor_fields_with_seeds(program, &BTreeMap::new())
}

pub(super) fn analyze_closed_ctor_fields_with_seeds(
    program: &SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> CtorFieldLayoutMap {
    let fn_count = program.funcs.len();
    let mut fn_idx_by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for (fi, f) in program.funcs.iter().enumerate() {
        fn_idx_by_name.insert(f.name.as_str(), fi);
    }

    // 1. Track which constructor tags may flow into each (func_idx, vreg), and which vregs
    //    may originate from a public function's non-raw parameter.
    let mut tags_of: Vec<Vec<BTreeSet<u32>>> = program
        .funcs
        .iter()
        .map(|f| vec![BTreeSet::new(); f.num_vregs])
        .collect();
    let mut from_pub_param: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| vec![false; f.num_vregs])
        .collect();
    let mut escaping_tags: BTreeSet<u32> = BTreeSet::new();

    for (fi, f) in program.funcs.iter().enumerate() {
        if f.is_pub {
            for &p in &f.params {
                let pty = f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown);
                if !is_raw_val_type(pty) && p < f.num_vregs {
                    from_pub_param[fi][p] = true;
                }
            }
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::AllocCon { dst, tag, .. } | SsaInst::AllocReuse { dst, tag, .. } =
                    inst
                    && *dst < f.num_vregs
                {
                    tags_of[fi][*dst].insert(*tag);
                }
            }
        }
    }

    // Precompute tag comparison checks: LoadTag { dst: tag_v, src } + BinOp(Eq, tag_v, const_tag)
    let mut tag_checks_per_fn: Vec<Vec<(VReg, u32)>> = vec![Vec::new(); fn_count];
    for (fi, f) in program.funcs.iter().enumerate() {
        let mut load_tag_src: BTreeMap<VReg, VReg> = BTreeMap::new();
        let mut const_ints: BTreeMap<VReg, i64> = BTreeMap::new();
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::LoadTag { dst, src } => {
                        load_tag_src.insert(*dst, *src);
                    }
                    SsaInst::ConstInt { dst, val } => {
                        const_ints.insert(*dst, *val);
                    }
                    _ => {}
                }
            }
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::BinOp {
                    op: PrimOp::Eq,
                    lhs,
                    rhs,
                    ..
                } = inst
                {
                    if let (Some(&src), Some(&tag_val)) =
                        (load_tag_src.get(lhs), const_ints.get(rhs))
                        && let Ok(tag_u32) = u32::try_from(tag_val)
                    {
                        tag_checks_per_fn[fi].push((src, tag_u32));
                    } else if let (Some(&src), Some(&tag_val)) =
                        (load_tag_src.get(rhs), const_ints.get(lhs))
                        && let Ok(tag_u32) = u32::try_from(tag_val)
                    {
                        tag_checks_per_fn[fi].push((src, tag_u32));
                    }
                }
            }
        }
    }

    // Fixed-point propagation of tags_of and from_pub_param
    let mut changed = true;
    while changed {
        changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let mut propagate_edge = |src_fi: usize, src_v: VReg, dst_fi: usize, dst_v: VReg| {
                if src_v >= tags_of[src_fi].len() || dst_v >= tags_of[dst_fi].len() {
                    return;
                }
                if src_fi == dst_fi && src_v == dst_v {
                    return;
                }
                let src_tags = tags_of[src_fi][src_v].clone();
                for t in src_tags {
                    if tags_of[dst_fi][dst_v].insert(t) {
                        changed = true;
                    }
                }
                if from_pub_param[src_fi][src_v] && !from_pub_param[dst_fi][dst_v] {
                    from_pub_param[dst_fi][dst_v] = true;
                    changed = true;
                }
            };

            for bb in &f.blocks {
                for inst in &bb.insts {
                    match inst {
                        SsaInst::Copy { dst, src } | SsaInst::Force { dst, src } => {
                            propagate_edge(fi, *src, fi, *dst);
                        }
                        SsaInst::Select {
                            dst,
                            then_val,
                            else_val,
                            ..
                        } => {
                            propagate_edge(fi, *then_val, fi, *dst);
                            propagate_edge(fi, *else_val, fi, *dst);
                        }
                        SsaInst::AllocCon { dst, fields, .. }
                        | SsaInst::AllocReuse { dst, fields, .. } => {
                            for &fv in fields {
                                propagate_edge(fi, fv, fi, *dst);
                            }
                        }
                        SsaInst::Call {
                            dst,
                            func: callee,
                            args,
                        } => {
                            if let Some(&cfi) = fn_idx_by_name.get(callee.as_str()) {
                                for (idx, &arg) in args.iter().enumerate() {
                                    if let Some(&cp) = program.funcs[cfi].params.get(idx) {
                                        propagate_edge(fi, arg, cfi, cp);
                                    }
                                }
                                for cbb in &program.funcs[cfi].blocks {
                                    if let SsaTerm::Return { val } = cbb.term {
                                        propagate_edge(cfi, val, fi, *dst);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                match &bb.term {
                    SsaTerm::Br { target, args } => {
                        if let Some(tbb) = f.blocks.get(*target) {
                            for (idx, &a) in args.iter().enumerate() {
                                if let Some(&tp) = tbb.params.get(idx) {
                                    propagate_edge(fi, a, fi, tp);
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
                        if let Some(tbb) = f.blocks.get(*then_target) {
                            for (idx, &a) in then_args.iter().enumerate() {
                                if let Some(&tp) = tbb.params.get(idx) {
                                    propagate_edge(fi, a, fi, tp);
                                }
                            }
                        }
                        if let Some(ebb) = f.blocks.get(*else_target) {
                            for (idx, &a) in else_args.iter().enumerate() {
                                if let Some(&ep) = ebb.params.get(idx) {
                                    propagate_edge(fi, a, fi, ep);
                                }
                            }
                        }
                    }
                    SsaTerm::TailCall {
                        func: callee, args, ..
                    } => {
                        if let Some(&cfi) = fn_idx_by_name.get(callee.as_str()) {
                            for (idx, &arg) in args.iter().enumerate() {
                                if let Some(&cp) = program.funcs[cfi].params.get(idx) {
                                    propagate_edge(fi, arg, cfi, cp);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 2. Collect escaping constructor tags.
    for (fi, f) in program.funcs.iter().enumerate() {
        for &(src, tag) in &tag_checks_per_fn[fi] {
            if src < from_pub_param[fi].len() && from_pub_param[fi][src] {
                escaping_tags.insert(tag);
            }
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { captures, .. }
                    | SsaInst::MakeBounceClosure { captures, .. }
                    | SsaInst::AllocThunk { captures, .. } => {
                        for &c in captures {
                            if c < tags_of[fi].len() {
                                escaping_tags.extend(tags_of[fi][c].iter().copied());
                            }
                        }
                    }
                    SsaInst::HostCall { args, .. } => {
                        for &a in args {
                            if a < tags_of[fi].len() {
                                escaping_tags.extend(tags_of[fi][a].iter().copied());
                            }
                        }
                    }
                    SsaInst::Builtin { name, args, .. } if name == REINTERPRET_BUILTIN => {
                        if let Some(tags) = tags_of[fi].get(args[0]) {
                            escaping_tags.extend(tags.iter().copied());
                        }
                    }
                    SsaInst::MakeImmortal { obj }
                    | SsaInst::MakeCyclic { obj }
                    | SsaInst::ExcThrow { val: obj } => {
                        if *obj < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*obj].iter().copied());
                        }
                    }
                    SsaInst::StoreField { val, .. } => {
                        if *val < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*val].iter().copied());
                        }
                    }
                    SsaInst::BinOp {
                        op: PrimOp::RefSet,
                        rhs,
                        ..
                    } => {
                        if *rhs < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*rhs].iter().copied());
                        }
                    }
                    SsaInst::UnOp {
                        op: PrimOp::RefNew,
                        arg,
                        ..
                    } => {
                        if *arg < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*arg].iter().copied());
                        }
                    }
                    SsaInst::TriOp {
                        op: PrimOp::ArraySet,
                        arg2,
                        ..
                    } if *arg2 < tags_of[fi].len() => {
                        escaping_tags.extend(tags_of[fi][*arg2].iter().copied());
                    }
                    _ => {}
                }
            }
            if f.is_pub
                && let SsaTerm::Return { val } = bb.term
                && val < tags_of[fi].len()
            {
                escaping_tags.extend(tags_of[fi][val].iter().copied());
            }
        }
    }

    // 3. Aggregate exact field types across all AllocCon / AllocReuse sites per tag.
    let mut ctor_info_by_tag: BTreeMap<u32, &CtorInfo> = BTreeMap::new();
    for info in program.ctors.values() {
        ctor_info_by_tag.insert(info.tag, info);
    }

    let mut field_kinds_acc: BTreeMap<u32, Vec<Option<ValType>>> = BTreeMap::new();
    for f in &program.funcs {
        let local_types = infer_local_vreg_scalar_map(f, alloc_ctor_fields);
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::AllocCon {
                    dst, tag, fields, ..
                }
                | SsaInst::AllocReuse {
                    dst, tag, fields, ..
                } = inst
                {
                    let seeded = alloc_ctor_fields.get(&(f.name.clone(), *dst));
                    let entry = field_kinds_acc
                        .entry(*tag)
                        .or_insert_with(|| vec![None; fields.len()]);
                    if entry.len() < fields.len() {
                        entry.resize(fields.len(), Some(ValType::Unknown));
                    }
                    for (idx, &fv) in fields.iter().enumerate() {
                        let inferred_ty = local_types.get(fv).copied().unwrap_or(ValType::Unknown);
                        let seed_ty = seeded
                            .and_then(|s| s.get(idx).copied())
                            .unwrap_or(ValType::Unknown);
                        let site_ty = if inferred_ty != ValType::Unknown {
                            inferred_ty
                        } else {
                            seed_ty
                        };
                        let declared_ty = ctor_info_by_tag
                            .get(tag)
                            .and_then(|c| c.field_types.get(idx).copied())
                            .unwrap_or(ValType::Unknown);
                        let merged_site =
                            if declared_ty != ValType::Unknown && site_ty != declared_ty {
                                ValType::Unknown
                            } else {
                                site_ty
                            };
                        entry[idx] = join_val_type(entry[idx], Some(merged_site));
                    }
                }
            }
        }
    }

    let mut layout = CtorFieldLayoutMap::new();
    for (tag, acc_tys) in field_kinds_acc {
        let escaped = escaping_tags.contains(&tag);
        let kinds = acc_tys
            .into_iter()
            .map(|ty| {
                if escaped {
                    ClosedCtorFieldKind::Uniform
                } else {
                    match ty {
                        Some(ValType::Scalar) => ClosedCtorFieldKind::RawScalar,
                        Some(ValType::Unknown) | None => ClosedCtorFieldKind::Uniform,
                        Some(exact) => ClosedCtorFieldKind::Exact(exact),
                    }
                }
            })
            .collect();
        layout.insert(tag, kinds);
    }
    layout
}

pub(super) fn analyze_closed_ctor_fields_for_subset(
    program: &SsaProgram,
    func_indices: &[usize],
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> CtorFieldLayoutMap {
    let subset_funcs: Vec<SsaFunc> = func_indices
        .iter()
        .map(|&fi| program.funcs[fi].clone())
        .collect();
    let sub_prog = SsaProgram {
        closure_cycles: Default::default(),
        funcs: subset_funcs,
        ctors: BTreeMap::new(),
        host_effects: program.host_effects.clone(),
        reachable_ctors: None,
        origins: Vec::new(),
        thunk_origins: BTreeMap::new(),
        cafs: Vec::new(),
    };
    analyze_closed_ctor_fields_with_seeds(&sub_prog, alloc_ctor_fields)
}

pub(super) fn analyze_closed_ctor_fields_per_fn_with_seeds(
    program: &SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> Vec<CtorFieldLayoutMap> {
    let global = analyze_closed_ctor_fields_with_seeds(program, alloc_ctor_fields);
    let mut tag_ctor_counts: BTreeMap<u32, usize> = BTreeMap::new();
    for info in program.ctors.values() {
        *tag_ctor_counts.entry(info.tag).or_insert(0) += 1;
    }
    let has_colliding_tags = tag_ctor_counts.values().any(|&c| c > 1);
    if !has_colliding_tags || program.funcs.is_empty() {
        return vec![global; program.funcs.len()];
    }

    let n = program.funcs.len();
    let mut fn_idx_by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for (fi, f) in program.funcs.iter().enumerate() {
        fn_idx_by_name.insert(f.name.as_str(), fi);
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (fi, f) in program.funcs.iter().enumerate() {
        let mut add_edge = |callee: &str| {
            if let Some(&cfi) = fn_idx_by_name.get(callee) {
                adj[fi].push(cfi);
                adj[cfi].push(fi);
            }
        };
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Call { func: c, .. }
                    | SsaInst::MakeClosure { func: c, .. }
                    | SsaInst::MakeBounceClosure { func: c, .. }
                    | SsaInst::AllocThunk { func: c, .. }
                    | SsaInst::ThunkYield { cont_func: c, .. } => add_edge(c),
                    SsaInst::CafRef { caf, .. } => add_edge(&super::caf_entry_name(caf)),
                    _ => {}
                }
            }
            if let SsaTerm::TailCall { func: c, .. } = &bb.term {
                add_edge(c);
            }
        }
    }

    let mut comp_id = vec![usize::MAX; n];
    let mut comp_layouts: Vec<CtorFieldLayoutMap> = Vec::new();
    for start in 0..n {
        if comp_id[start] != usize::MAX {
            continue;
        }
        let cid = comp_layouts.len();
        let mut stack = vec![start];
        let mut members = Vec::new();
        comp_id[start] = cid;
        while let Some(u) = stack.pop() {
            members.push(u);
            for &v in &adj[u] {
                if comp_id[v] == usize::MAX {
                    comp_id[v] = cid;
                    stack.push(v);
                }
            }
        }
        let mut sub_layout =
            analyze_closed_ctor_fields_for_subset(program, &members, alloc_ctor_fields);
        for (tag, kinds) in &global {
            if tag_ctor_counts.get(tag).copied().unwrap_or(0) <= 1 {
                sub_layout.insert(*tag, kinds.clone());
            }
        }
        comp_layouts.push(sub_layout);
    }

    (0..n).map(|fi| comp_layouts[comp_id[fi]].clone()).collect()
}

pub(super) fn compute_known_tags_per_bb(func: &SsaFunc) -> Vec<BTreeMap<VReg, u32>> {
    let num_bbs = func.blocks.len();
    let mut known_tags: Vec<BTreeMap<VReg, u32>> = vec![BTreeMap::new(); num_bbs];
    let mut load_tag_src: BTreeMap<VReg, VReg> = BTreeMap::new();
    let mut const_ints: BTreeMap<VReg, i64> = BTreeMap::new();
    let mut eq_tag_cond: BTreeMap<VReg, (VReg, u32)> = BTreeMap::new();

    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                SsaInst::LoadTag { dst, src } => {
                    load_tag_src.insert(*dst, *src);
                }
                SsaInst::ConstInt { dst, val } => {
                    const_ints.insert(*dst, *val);
                }
                _ => {}
            }
        }
    }
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::BinOp {
                dst,
                op: PrimOp::Eq,
                lhs,
                rhs,
                ..
            } = inst
            {
                if let (Some(&src), Some(&tag_val)) = (load_tag_src.get(lhs), const_ints.get(rhs))
                    && let Ok(tag_u32) = u32::try_from(tag_val)
                {
                    eq_tag_cond.insert(*dst, (src, tag_u32));
                } else if let (Some(&src), Some(&tag_val)) =
                    (load_tag_src.get(rhs), const_ints.get(lhs))
                    && let Ok(tag_u32) = u32::try_from(tag_val)
                {
                    eq_tag_cond.insert(*dst, (src, tag_u32));
                }
            }
        }
    }

    let mut pred_count = vec![0usize; num_bbs];
    for bb in &func.blocks {
        for target in term_targets(&bb.term) {
            if target < num_bbs {
                pred_count[target] += 1;
            }
        }
    }

    for (bi, bb) in func.blocks.iter().enumerate() {
        for inst in &bb.insts {
            match inst {
                SsaInst::AllocCon { dst, tag, .. } | SsaInst::AllocReuse { dst, tag, .. } => {
                    known_tags[bi].insert(*dst, *tag);
                }
                SsaInst::Copy { dst, src } => {
                    if let Some(&tag) = known_tags[bi].get(src) {
                        known_tags[bi].insert(*dst, tag);
                    }
                }
                _ => {}
            }
        }
        if let SsaTerm::CondBr {
            cond, then_target, ..
        } = bb.term
            && let Some(&(src, tag)) = eq_tag_cond.get(&cond)
            && then_target < num_bbs
            && pred_count[then_target] == 1
        {
            known_tags[then_target].insert(src, tag);
        }
    }

    known_tags
}

pub fn infer_vreg_types(program: &mut SsaProgram, stats: &mut OptimizationStats) {
    let empty_seeds = BTreeMap::new();
    let _ = infer_vreg_types_impl(program, &empty_seeds, stats, true);
}

/// Runs HLIR type inference and closed-constructor analysis exactly once, returning the
/// layout summary for reuse by LLIR boxing lowering (root ADR 0149 I2).
pub fn infer_vreg_types_with_analysis(
    program: &mut SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    stats: &mut OptimizationStats,
) -> HlirTypeAnalysis {
    infer_vreg_types_impl(program, alloc_ctor_fields, stats, true)
}

pub(super) fn infer_vreg_types_impl(
    program: &mut SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    stats: &mut OptimizationStats,
    use_ctor_layout: bool,
) -> HlirTypeAnalysis {
    let (ctor_layouts, closed_ctor_analysis_runs) = if use_ctor_layout {
        (
            analyze_closed_ctor_fields_per_fn_with_seeds(program, alloc_ctor_fields),
            1,
        )
    } else {
        (vec![CtorFieldLayoutMap::new(); program.funcs.len()], 0)
    };
    let mut fn_syms = SymTable::with_capacity(program.funcs.len());
    let mut func_ids = Vec::with_capacity(program.funcs.len());
    let mut func_ret_types = Vec::with_capacity(program.funcs.len());
    let mut func_param_types: Vec<Vec<ValType>> = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let id = fn_syms.intern(&f.name);
        let idx = id.as_usize();
        func_ids.push(idx);
        let pts: Vec<ValType> = f
            .params
            .iter()
            .map(|r| f.vreg_types.get(*r).copied().unwrap_or(ValType::Unknown))
            .collect();
        if idx < func_ret_types.len() {
            func_ret_types[idx] = f.ret_type;
            func_param_types[idx] = pts;
        } else {
            func_ret_types.push(f.ret_type);
            func_param_types.push(pts);
        }
    }
    let fn_count = fn_syms.len();
    let mut closure_captured = BitSet::with_bits(fn_count);
    let mut thunk_target_fns = BitSet::with_bits(fn_count);
    for f in &program.funcs {
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { func, .. } | SsaInst::MakeBounceClosure { func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            closure_captured.insert(id.as_usize());
                        }
                    }
                    SsaInst::AllocThunk { func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            closure_captured.insert(id.as_usize());
                            thunk_target_fns.insert(id.as_usize());
                        }
                    }
                    // A CAF cell calls its entry like a thunk; keep the entry's boxed ABI (ADR 0162).
                    SsaInst::CafRef { caf, .. } => {
                        if let Some(id) = fn_syms.get(&super::caf_entry_name(caf)) {
                            closure_captured.insert(id.as_usize());
                            thunk_target_fns.insert(id.as_usize());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let _ = &thunk_target_fns;
    let closure_shapes = closure_shapes(program, &fn_syms);
    let closure_arity: Vec<Option<usize>> = closure_shapes
        .iter()
        .map(|shape| shape.map(|s| s.arity))
        .collect();

    // Identify locally-closed closure functions: every MakeClosure referencing `fid`
    // flows strictly to ApplyClosure / TailApplyClosure callees and never escapes.
    let mut closure_escapes = BitSet::with_bits(fn_count);
    let mut all_closure_origins: Vec<Vec<ValOrigin>> = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let mut origins = vec![ValOrigin::None; f.num_vregs];
        mark_unknown_origins(f, &mut origins, |inst| {
            matches!(
                inst,
                SsaInst::MakeClosure { .. } | SsaInst::Copy { .. } | SsaInst::Select { .. }
            )
        });
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { dst, func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            origins[*dst] = ValOrigin::One(id.as_usize());
                        }
                    }
                    SsaInst::MakeBounceClosure { func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            closure_escapes.insert(id.as_usize());
                        }
                    }
                    _ => {}
                }
            }
        }
        // Simple forward propagation for Copy/Select/block args.
        let mut o_changed = true;
        while o_changed {
            o_changed = false;
            for bb in &f.blocks {
                for inst in &bb.insts {
                    match inst {
                        SsaInst::Copy { dst, src } => {
                            let next = ValOrigin::join(origins[*dst], origins[*src]);
                            if next != origins[*dst] {
                                origins[*dst] = next;
                                o_changed = true;
                            }
                        }
                        SsaInst::Select {
                            dst,
                            then_val,
                            else_val,
                            ..
                        } => {
                            let j = ValOrigin::join(origins[*then_val], origins[*else_val]);
                            let next = ValOrigin::join(origins[*dst], j);
                            if next != origins[*dst] {
                                origins[*dst] = next;
                                o_changed = true;
                            }
                        }
                        _ => {}
                    }
                }
                match &bb.term {
                    SsaTerm::Br { target, args } => {
                        if let Some(tbb) = f.blocks.get(*target) {
                            for (&p, &a) in tbb.params.iter().zip(args.iter()) {
                                let next = ValOrigin::join(origins[p], origins[a]);
                                if next != origins[p] {
                                    origins[p] = next;
                                    o_changed = true;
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
                            if let Some(tbb) = f.blocks.get(*target) {
                                for (&p, &a) in tbb.params.iter().zip(args.iter()) {
                                    let next = ValOrigin::join(origins[p], origins[a]);
                                    if next != origins[p] {
                                        origins[p] = next;
                                        o_changed = true;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mark_escape = |v: VReg, origins: &[ValOrigin], esc: &mut BitSet| {
            if let Some(ValOrigin::One(id)) = origins.get(v).copied() {
                esc.insert(id);
            }
        };
        // A closure that meets another value in one register is called where it is not known.
        let mark_flow = |src: VReg, dst: VReg, origins: &[ValOrigin], esc: &mut BitSet| {
            if origins.get(src) != origins.get(dst) {
                mark_escape(src, origins, esc);
            }
        };
        let mark_block_args =
            |target: usize, args: &[VReg], origins: &[ValOrigin], esc: &mut BitSet| {
                if let Some(tbb) = f.blocks.get(target) {
                    for (&p, &a) in tbb.params.iter().zip(args) {
                        mark_flow(a, p, origins, esc);
                    }
                }
            };
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Copy { dst, src } => {
                        mark_flow(*src, *dst, &origins, &mut closure_escapes);
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } => {
                        mark_flow(*then_val, *dst, &origins, &mut closure_escapes);
                        mark_flow(*else_val, *dst, &origins, &mut closure_escapes);
                    }
                    SsaInst::Dup { .. } | SsaInst::Drop { .. } => {}
                    SsaInst::ApplyClosure { args, .. } => {
                        for &a in args {
                            mark_escape(a, &origins, &mut closure_escapes);
                        }
                    }
                    other => {
                        for_each_inst_input(other, |r| {
                            mark_escape(r, &origins, &mut closure_escapes);
                        });
                    }
                }
            }
            match &bb.term {
                SsaTerm::Return { val } => mark_escape(*val, &origins, &mut closure_escapes),
                SsaTerm::TailCall { args, .. } => {
                    for &a in args {
                        mark_escape(a, &origins, &mut closure_escapes);
                    }
                }
                SsaTerm::TailApplyClosure { args, .. } => {
                    for &a in args {
                        mark_escape(a, &origins, &mut closure_escapes);
                    }
                }
                SsaTerm::Br { target, args } => {
                    mark_block_args(*target, args, &origins, &mut closure_escapes);
                }
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    mark_block_args(*then_target, then_args, &origins, &mut closure_escapes);
                    mark_block_args(*else_target, else_args, &origins, &mut closure_escapes);
                }
                SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => {}
            }
        }
        all_closure_origins.push(origins);
    }

    let reachable_per_func: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| compute_reachable_blocks(&f.blocks))
        .collect();
    let flow = TypeFlow::new(
        program,
        &fn_syms,
        &reachable_per_func,
        &all_closure_origins,
        &closure_escapes,
        &closure_shapes,
    );

    // Only what can change is done again: a function whose own types, parameter types, or
    // callees' return types differ from what its last inference read, and the parameters of a
    // function when the types in one of its callers changed. The order and the number of the
    // rounds are those of a pass over all functions.
    let mut pending: BTreeSet<usize> = (0..program.funcs.len()).collect();
    let mut stale_calls: BTreeSet<usize> = (0..fn_count).collect();
    // The functions that return a `HeapPtr` that is never a thunk.
    let mut returns_evaluated = BitSet::with_bits(fn_count);
    let max_iters = program.funcs.len() * 2 + 4;
    for _ in 0..max_iters {
        let mut changed = false;
        let mut next_round = BTreeSet::new();
        while let Some(fi) = pending.pop_first() {
            let func = &mut program.funcs[fi];
            let fid = func_ids[fi];
            let pts = &func_param_types[fid];
            let before = func.vreg_types.clone();
            for (idx, &r) in func.params.iter().enumerate() {
                if r < func.vreg_types.len()
                    && func.vreg_types[r] == ValType::Unknown
                    && let Some(&pt) = pts.get(idx)
                    && pt != ValType::Unknown
                {
                    func.vreg_types[r] = pt;
                }
            }
            let input = func.vreg_types.clone();
            let thunk_origins = infer_func_vreg_types(
                func,
                &fn_syms,
                &func_ret_types,
                &returns_evaluated,
                &closure_arity,
                use_ctor_layout.then_some(&ctor_layouts[fi]),
                alloc_ctor_fields,
            );
            if func.vreg_types != input {
                next_round.insert(fi);
            }
            if func.vreg_types != before {
                stale_calls.extend(&flow.callees[fi]);
            }

            let mut return_changed = false;
            let reachable = &reachable_per_func[fi];
            if !func.is_pub && func.ret_type == ValType::Unknown {
                let mut ret_acc: Option<ValType> = None;
                for (bi, bb) in func.blocks.iter().enumerate() {
                    if !reachable[bi] {
                        continue;
                    }
                    match &bb.term {
                        SsaTerm::Return { val } => {
                            let ty = func
                                .vreg_types
                                .get(*val)
                                .copied()
                                .unwrap_or(ValType::Unknown);
                            ret_acc = join_val_type(ret_acc, Some(ty));
                        }
                        SsaTerm::TailCall { func: callee, .. } => {
                            if callee != &func.name {
                                let ty = fn_syms
                                    .get(callee)
                                    .map_or(ValType::Unknown, |id| func_ret_types[id.as_usize()]);
                                ret_acc = join_val_type(ret_acc, Some(ty));
                            }
                        }
                        SsaTerm::TailApplyClosure { closure, args } => {
                            let ty = all_closure_origins
                                .get(fi)
                                .and_then(|o| o.get(*closure).copied())
                                .and_then(|orig| match orig {
                                    ValOrigin::One(cid)
                                        if closure_arity[cid] == Some(args.len()) =>
                                    {
                                        let rt = func_ret_types[cid];
                                        if is_raw_val_type(rt) {
                                            Some(ValType::Unknown)
                                        } else {
                                            Some(rt)
                                        }
                                    }
                                    _ => None,
                                })
                                .unwrap_or(ValType::Unknown);
                            ret_acc = join_val_type(ret_acc, Some(ty));
                        }
                        _ => {}
                    }
                }
                if let Some(inferred_ret) = ret_acc
                    && inferred_ret != ValType::Unknown
                    && func_ret_types[fid] != inferred_ret
                {
                    func_ret_types[fid] = inferred_ret;
                    return_changed = true;
                }
            }
            if func_ret_types[fid] == ValType::HeapPtr
                && !returns_evaluated.contains(fid)
                && func.blocks.iter().zip(reachable).all(|(bb, &reachable)| {
                    !reachable
                        || match &bb.term {
                            SsaTerm::Return { val } => {
                                thunk_origins.get(*val) == Some(&ValOrigin::NonTarget)
                            }
                            SsaTerm::TailCall { func: callee, .. } => {
                                callee == &func.name
                                    || fn_syms
                                        .get(callee)
                                        .is_some_and(|id| returns_evaluated.contains(id.as_usize()))
                            }
                            SsaTerm::TailApplyClosure { .. } => false,
                            _ => true,
                        }
                })
            {
                returns_evaluated.insert(fid);
                return_changed = true;
            }
            if return_changed {
                changed = true;
                for &reader in &flow.return_readers[fid] {
                    if reader > fi {
                        pending.insert(reader);
                    } else {
                        next_round.insert(reader);
                    }
                }
            }
        }

        // Propagate direct Call / TailCall and locally-closed ApplyClosure argument types.
        for fid in std::mem::take(&mut stale_calls) {
            let Some(fi) = flow.function_of[fid] else {
                continue;
            };
            let func = &program.funcs[fi];
            let is_locally_closed_closure = closure_captured.contains(fid)
                && !closure_escapes.contains(fid)
                && !thunk_target_fns.contains(fid);
            if func.is_pub
                || func.name == "main"
                || (closure_captured.contains(fid) && !is_locally_closed_closure)
                || (is_locally_closed_closure && closure_shapes[fid].is_none())
            {
                continue;
            }
            let pts = &mut func_param_types[fid];
            for (i, inc) in flow.parameter_types(program, fid).into_iter().enumerate() {
                if let Some(ty) = inc
                    && ty != ValType::Unknown
                    && (!is_locally_closed_closure || !is_raw_val_type(ty))
                    && pts.get(i).copied() == Some(ValType::Unknown)
                {
                    pts[i] = ty;
                    changed = true;
                    next_round.insert(fi);
                }
            }
        }

        if !changed {
            break;
        }
        pending = next_round;
    }

    for (fi, func) in program.funcs.iter_mut().enumerate() {
        let inferred_ret = func_ret_types[func_ids[fi]];
        // CAF entries are called through the thunk ABI and return uniform values (ADR 0162).
        if func.ret_type == ValType::Unknown
            && inferred_ret != ValType::Unknown
            && !func.name.starts_with(super::CAF_ENTRY_PREFIX)
        {
            func.ret_type = inferred_ret;
        }
    }

    stats.scalar_vregs = 0;
    stats.heap_ptr_vregs = 0;
    stats.small_int_vregs = 0;
    stats.unknown_vregs = 0;
    for func in &mut program.funcs {
        for bb in &mut func.blocks {
            bb.insts.retain(|inst| {
                if let SsaInst::Dup { src } | SsaInst::Drop { src } = inst
                    && func.vreg_types.get(*src) == Some(&ValType::Scalar)
                {
                    stats.rc_scalar_skipped += 1;
                    false
                } else {
                    true
                }
            });
        }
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
                ValType::HeapPtr
                | ValType::HostOpaque
                | ValType::Bytes
                | ValType::EffectWitness => stats.heap_ptr_vregs += 1,
                ValType::SmallInt => stats.small_int_vregs += 1,
                ValType::Unknown => stats.unknown_vregs += 1,
            }
        }
    }

    HlirTypeAnalysis {
        ctor_layouts,
        closed_ctor_analysis_runs,
    }
}

/// How the closures of one function are built and called.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ClosureShape {
    /// The captured values are the first parameters of the function.
    captures: usize,
    /// The number of the parameters after the captured values.
    arity: usize,
}

/// The shapes by function id. `None` when no closure of the function is built, or when two
/// places capture different numbers of values.
fn closure_shapes(program: &SsaProgram, fn_syms: &SymTable) -> Vec<Option<ClosureShape>> {
    let mut params = vec![0; fn_syms.len()];
    for f in &program.funcs {
        if let Some(id) = fn_syms.get(&f.name) {
            params[id.as_usize()] = f.params.len();
        }
    }
    let mut captured: Vec<Option<usize>> = vec![None; fn_syms.len()];
    let mut mixed = BitSet::with_bits(fn_syms.len());
    for inst in program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|bb| &bb.insts)
    {
        if let SsaInst::MakeClosure { func, captures, .. } = inst
            && let Some(id) = fn_syms.get(func)
        {
            let id = id.as_usize();
            if captured[id].is_some_and(|n| n != captures.len()) {
                mixed.insert(id);
            }
            captured[id] = Some(captures.len());
        }
    }
    (0..fn_syms.len())
        .map(|id| {
            let captures = captured[id].filter(|_| !mixed.contains(id))?;
            let arity = params[id].checked_sub(captures)?;
            Some(ClosureShape { captures, arity })
        })
        .collect()
}

/// Marks the parameters of the function and the results of the instructions that `known` leaves
/// out: what they hold is not followed.
fn mark_unknown_origins(
    func: &SsaFunc,
    origins: &mut [ValOrigin],
    known: impl Fn(&SsaInst) -> bool,
) {
    let results = func
        .blocks
        .iter()
        .flat_map(|bb| &bb.insts)
        .filter(|inst| !known(inst))
        .filter_map(inst_dst);
    for r in func.params.iter().copied().chain(results) {
        if let Some(slot) = origins.get_mut(r) {
            *slot = ValOrigin::Mixed;
        }
    }
}

/// A reachable call of a function.
struct FlowCall {
    /// The position in the program of the calling function.
    caller: usize,
    /// The parameter that gets the first argument: the captured values come before it.
    first: usize,
    args: Vec<VReg>,
}

/// Which functions read the types of which others. Function ids are those of `fn_syms`.
struct TypeFlow {
    /// The position in the program of the function with this id.
    function_of: Vec<Option<usize>>,
    /// The reachable calls of this id.
    calls: Vec<Vec<FlowCall>>,
    /// The ids that the function at this position calls.
    callees: Vec<BTreeSet<usize>>,
    /// The positions of the functions whose inference may read the return type of this id.
    return_readers: Vec<BTreeSet<usize>>,
}

impl TypeFlow {
    fn new(
        program: &SsaProgram,
        fn_syms: &SymTable,
        reachable: &[Vec<bool>],
        closure_origins: &[Vec<ValOrigin>],
        closure_escapes: &BitSet,
        closure_shapes: &[Option<ClosureShape>],
    ) -> Self {
        let mut flow = Self {
            function_of: vec![None; fn_syms.len()],
            calls: (0..fn_syms.len()).map(|_| Vec::new()).collect(),
            callees: vec![BTreeSet::new(); program.funcs.len()],
            return_readers: vec![BTreeSet::new(); fn_syms.len()],
        };
        let id_of = |name: &str| fn_syms.get(name).map(|id| id.as_usize());
        for (fi, func) in program.funcs.iter().enumerate() {
            if let Some(id) = id_of(&func.name) {
                flow.function_of[id] = Some(fi);
            }
            let closed_closure = |closure: VReg| match closure_origins[fi].get(closure) {
                Some(&ValOrigin::One(id)) if !closure_escapes.contains(id) => {
                    closure_shapes[id].map(|shape| (id, shape.captures))
                }
                _ => None,
            };
            for (bi, bb) in func.blocks.iter().enumerate() {
                let mut call = |target: Option<(usize, usize)>, args: &[VReg]| {
                    if let Some((id, first)) = target
                        && reachable[fi][bi]
                    {
                        flow.calls[id].push(FlowCall {
                            caller: fi,
                            first,
                            args: args.to_vec(),
                        });
                        flow.callees[fi].insert(id);
                    }
                };
                let mut named = Vec::new();
                for inst in &bb.insts {
                    match inst {
                        SsaInst::Call { func, args, .. } => {
                            call(id_of(func).map(|id| (id, 0)), args);
                            named.push(id_of(func));
                        }
                        SsaInst::ApplyClosure { closure, args, .. } => {
                            call(closed_closure(*closure), args);
                        }
                        SsaInst::MakeClosure { func, .. }
                        | SsaInst::MakeBounceClosure { func, .. }
                        | SsaInst::AllocThunk { func, .. } => named.push(id_of(func)),
                        SsaInst::CafRef { caf, .. } => {
                            named.push(id_of(&super::caf_entry_name(caf)));
                        }
                        _ => {}
                    }
                }
                match &bb.term {
                    SsaTerm::TailCall { func, args } => {
                        call(id_of(func).map(|id| (id, 0)), args);
                        named.push(id_of(func));
                    }
                    SsaTerm::TailApplyClosure { closure, args } => {
                        call(closed_closure(*closure), args);
                    }
                    _ => {}
                }
                for id in named.into_iter().flatten() {
                    flow.return_readers[id].insert(fi);
                }
            }
        }
        flow
    }

    /// The joined types that the parameters of `id` get in all its calls. A parameter that a call
    /// does not give is unknown: it is a captured value, or a later call gives it.
    fn parameter_types(&self, program: &SsaProgram, id: usize) -> Vec<Option<ValType>> {
        let count = self.function_of[id].map_or(0, |fi| program.funcs[fi].params.len());
        let mut types = vec![None; count];
        for call in &self.calls[id] {
            let given = &program.funcs[call.caller].vreg_types;
            for (i, ty) in types.iter_mut().enumerate() {
                let incoming = i
                    .checked_sub(call.first)
                    .and_then(|k| call.args.get(k))
                    .and_then(|&a| given.get(a).copied());
                *ty = join_val_type(*ty, Some(incoming.unwrap_or(ValType::Unknown)));
            }
        }
        types
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ValOrigin {
    None,
    One(usize),
    /// Not a thunk or a closure of a known function. For thunks: already evaluated.
    NonTarget,
    Mixed,
}

impl ValOrigin {
    const fn join(a: Self, b: Self) -> Self {
        match (a, b) {
            (Self::None, x) | (x, Self::None) => x,
            (Self::One(x), Self::One(y)) if x == y => Self::One(x),
            (Self::NonTarget, Self::NonTarget) => Self::NonTarget,
            _ => Self::Mixed,
        }
    }
}

pub(super) fn join_val_type(cur: Option<ValType>, incoming: Option<ValType>) -> Option<ValType> {
    match (cur, incoming) {
        (None, other) => other,
        (other, None) => other,
        (Some(a), Some(b)) => {
            if a == b {
                Some(a)
            } else {
                Some(ValType::Unknown)
            }
        }
    }
}

fn join_origin(origins: &mut [ValOrigin], reg: VReg, incoming: ValOrigin) -> bool {
    let Some(slot) = origins.get_mut(reg) else {
        return false;
    };
    let next = ValOrigin::join(*slot, incoming);
    let changed = next != *slot;
    *slot = next;
    changed
}

pub(super) fn update_vreg_type(
    types: &mut [Option<ValType>],
    reg: VReg,
    incoming: Option<ValType>,
) -> bool {
    let Some(slot) = types.get_mut(reg) else {
        return false;
    };
    let next = join_val_type(*slot, incoming);
    if next != *slot {
        *slot = next;
        true
    } else {
        false
    }
}

/// Infers the types of the registers of `func`, and returns which thunk each may hold.
/// `returns_evaluated` has the functions that never return a thunk.
pub(super) fn infer_func_vreg_types(
    func: &mut SsaFunc,
    fn_syms: &SymTable,
    func_ret_types: &[ValType],
    returns_evaluated: &BitSet,
    closure_arity: &[Option<usize>],
    ctor_layout: Option<&CtorFieldLayoutMap>,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> Vec<ValOrigin> {
    let n = func.num_vregs;
    let mut types: Vec<Option<ValType>> = vec![None; n];
    let mut thunk_origins: Vec<ValOrigin> = vec![ValOrigin::None; n];
    let mut closure_origins: Vec<ValOrigin> = vec![ValOrigin::None; n];
    let known_tags = compute_known_tags_per_bb(func);
    mark_unknown_origins(func, &mut thunk_origins, |inst| {
        matches!(
            inst,
            SsaInst::AllocCon { .. }
                | SsaInst::AllocReuse { .. }
                | SsaInst::MakeBounceClosure { .. }
                | SsaInst::ConstStr { .. }
                | SsaInst::MakeClosure { .. }
                | SsaInst::AllocThunk { .. }
                | SsaInst::CafRef { .. }
                | SsaInst::Force { .. }
                | SsaInst::Call { .. }
                | SsaInst::Copy { .. }
                | SsaInst::Select { .. }
        )
    });
    mark_unknown_origins(func, &mut closure_origins, |inst| {
        matches!(
            inst,
            SsaInst::MakeClosure { .. } | SsaInst::Copy { .. } | SsaInst::Select { .. }
        )
    });

    for &r in &func.params {
        if r < n {
            let pty = func.vreg_types.get(r).copied().unwrap_or(ValType::Unknown);
            update_vreg_type(&mut types, r, Some(pty));
        }
    }

    loop {
        let mut changed = false;
        for (bi, bb) in func.blocks.iter().enumerate() {
            let bb_tags = &known_tags[bi];
            for inst in &bb.insts {
                match inst {
                    SsaInst::ConstInt { dst, .. }
                    | SsaInst::ConstBool { dst, .. }
                    | SsaInst::LoadTag { dst, .. }
                    | SsaInst::ClosureFlags { dst, .. }
                    | SsaInst::DropReuse { dst_token: dst, .. }
                    | SsaInst::ExcCheck { dst } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::ExcTake { dst } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Unknown));
                    }
                    SsaInst::UnOp { dst, op, arg, .. } => {
                        let a_ty = types.get(*arg).copied().flatten();
                        let ty = match op {
                            PrimOp::CharToStr
                            | PrimOp::IntToStr
                            | PrimOp::RefNew
                            | PrimOp::ArrayUnshare
                            | PrimOp::ExactNew => ValType::HeapPtr,
                            PrimOp::BytesNew => ValType::Bytes,
                            PrimOp::RefGet => ValType::Unknown,
                            PrimOp::FNeg
                            | PrimOp::FSqrt
                            | PrimOp::FAbs
                            | PrimOp::IntToFloat
                            | PrimOp::FRound32
                            | PrimOp::BitsToFloat => ValType::Float64,
                            PrimOp::BitNot
                            | PrimOp::FloatToInt
                            | PrimOp::FloatToBits
                            | PrimOp::StrLen
                            | PrimOp::ArrayLen
                            | PrimOp::BytesLen
                            | PrimOp::ExactIsSmall
                            | PrimOp::ExactSmallVal
                            | PrimOp::ClosureArity
                            | PrimOp::ExactLen
                            | PrimOp::ExactNeg
                            | PrimOp::ExactIsNull
                            | PrimOp::ExactFailed => ValType::Scalar,
                            PrimOp::ExactFromSmall => ValType::SmallInt,
                            _ => {
                                if a_ty == Some(ValType::SmallInt)
                                    || func.ret_type == ValType::SmallInt
                                {
                                    ValType::SmallInt
                                } else {
                                    ValType::Scalar
                                }
                            }
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BinOp {
                        dst, op, lhs, rhs, ..
                    } => {
                        let l_ty = types.get(*lhs).copied().flatten();
                        let r_ty = types.get(*rhs).copied().flatten();
                        let is_cmp = matches!(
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
                                | PrimOp::FEq
                                | PrimOp::FNe
                                | PrimOp::FLt
                                | PrimOp::FLe
                                | PrimOp::FGt
                                | PrimOp::FGe
                                | PrimOp::StrEq
                        );
                        let is_small =
                            l_ty == Some(ValType::SmallInt) || r_ty == Some(ValType::SmallInt);
                        let ty =
                            if matches!(op, PrimOp::Append | PrimOp::ArrayNew | PrimOp::ExactToStr)
                            {
                                ValType::HeapPtr
                            } else if *op == PrimOp::ArrayGet {
                                ValType::Unknown
                            } else if matches!(
                                op,
                                PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv
                            ) {
                                ValType::Float64
                            } else if !is_cmp
                                && !matches!(
                                    op,
                                    PrimOp::BitAnd
                                        | PrimOp::BitOr
                                        | PrimOp::BitXor
                                        | PrimOp::Shl
                                        | PrimOp::AShr
                                        | PrimOp::LShr
                                        | PrimOp::UDiv
                                        | PrimOp::UMod
                                        | PrimOp::StrByteAt
                                        | PrimOp::RefSet
                                        | PrimOp::BytesGet
                                        | PrimOp::BytesGetU32
                                        | PrimOp::UMulHi
                                        | PrimOp::ExactWord
                                )
                                && is_small
                            {
                                ValType::SmallInt
                            } else {
                                ValType::Scalar
                            };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::ConstFloat { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Float64));
                    }
                    SsaInst::TriOp { dst, op, .. } => {
                        let ty = match op {
                            PrimOp::StrSlice => ValType::HeapPtr,
                            PrimOp::ExactFinish => ValType::SmallInt,
                            _ => ValType::Scalar,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BytesCopy { dst, .. } | SsaInst::BytesFill { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::HostOpaqueLit { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HostOpaque));
                    }
                    SsaInst::BigIntLit { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::SmallInt));
                    }
                    SsaInst::HostCall { dst, ret_type, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(*ret_type));
                    }
                    SsaInst::AllocCon { dst, .. }
                    | SsaInst::AllocReuse { dst, .. }
                    | SsaInst::MakeBounceClosure { dst, .. }
                    | SsaInst::ConstStr { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, ValOrigin::NonTarget);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::MakeClosure {
                        dst, func: callee, ..
                    } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, ValOrigin::NonTarget);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                        let orig = fn_syms
                            .get(callee)
                            .map_or(ValOrigin::Mixed, |id| ValOrigin::One(id.as_usize()));
                        if let Some(slot) = closure_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, orig);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::AllocThunk {
                        dst, func: callee, ..
                    } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        let orig = fn_syms
                            .get(callee)
                            .map_or(ValOrigin::Mixed, |id| ValOrigin::One(id.as_usize()));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, orig);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::CafRef { dst, caf } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        let orig = fn_syms
                            .get(&super::caf_entry_name(caf))
                            .map_or(ValOrigin::Mixed, |id| ValOrigin::One(id.as_usize()));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, orig);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Force { dst, src } => {
                        let incoming = match types.get(*src).copied().flatten() {
                            Some(ty) if is_raw_val_type(ty) => Some(ty),
                            Some(
                                ty @ (ValType::Bytes
                                | ValType::HostOpaque
                                | ValType::TaggedImm63
                                | ValType::SmallInt),
                            ) => Some(ty),
                            Some(_) | None => match thunk_origins.get(*src).copied() {
                                // Forcing an evaluated value gives the value itself.
                                Some(ValOrigin::NonTarget) => types.get(*src).copied().flatten(),
                                Some(ValOrigin::One(fid)) => {
                                    let rt = func_ret_types[fid];
                                    // `Force` also evaluates a thunk that the thunk returns, and
                                    // the type of that thunk says nothing about its value.
                                    if is_raw_val_type(rt)
                                        || (rt == ValType::HeapPtr
                                            && !returns_evaluated.contains(fid))
                                    {
                                        Some(ValType::Unknown)
                                    } else {
                                        Some(rt)
                                    }
                                }
                                _ => types.get(*src).copied().flatten().map(|_| ValType::Unknown),
                            },
                        };
                        changed |= update_vreg_type(&mut types, *dst, incoming);
                        changed |= join_origin(&mut thunk_origins, *dst, ValOrigin::NonTarget);
                    }
                    SsaInst::Builtin { dst, name, args } => {
                        let ty = match name.as_str() {
                            "List.range" | "List.reverse" => ValType::HeapPtr,
                            "List.length" | "List.isEmpty" | "String.length" => ValType::Scalar,
                            name => exact_builtin(name, args.len())
                                .map_or(ValType::Unknown, ExactFn::result),
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::Call {
                        dst, func: callee, ..
                    } => {
                        let ty = fn_syms
                            .get(callee)
                            .map_or(ValType::Unknown, |id| func_ret_types[id.as_usize()]);
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                        let evaluated = fn_syms
                            .get(callee)
                            .is_some_and(|id| returns_evaluated.contains(id.as_usize()));
                        let origin = if evaluated {
                            ValOrigin::NonTarget
                        } else {
                            ValOrigin::Mixed
                        };
                        changed |= join_origin(&mut thunk_origins, *dst, origin);
                    }
                    SsaInst::LoadField { dst, src, index } => {
                        let ty = if let Some(layout) = ctor_layout {
                            if let Some(&tag) = bb_tags.get(src) {
                                if let Some(kinds) = layout.get(&tag) {
                                    kinds
                                        .get(*index)
                                        .and_then(|k| k.exact_val_type())
                                        .unwrap_or(ValType::Unknown)
                                } else {
                                    alloc_ctor_fields
                                        .get(&(func.name.clone(), *src))
                                        .and_then(|fts| fts.get(*index).copied())
                                        .unwrap_or(ValType::Unknown)
                                }
                            } else {
                                ValType::Unknown
                            }
                        } else {
                            func.vreg_types
                                .get(*dst)
                                .copied()
                                .unwrap_or(ValType::Unknown)
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BoxInt { dst, .. } | SsaInst::BoxF64 { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Unknown));
                    }
                    SsaInst::ConstTaggedInt { dst, .. } | SsaInst::TagImm63 { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::TaggedImm63));
                    }
                    SsaInst::UnboxInt { dst, .. }
                    | SsaInst::UntagImm63 { dst, .. }
                    | SsaInst::DecodeBits { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::UnboxF64 { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Float64));
                    }
                    SsaInst::SimdSplat { dst, width, .. }
                    | SsaInst::SimdIota { dst, width, .. }
                    | SsaInst::SimdLoad { dst, width, .. }
                    | SsaInst::SimdBinOp { dst, width, .. } => {
                        let ty = match width {
                            SimdWidth::W128 => ValType::Simd128,
                            SimdWidth::W256 => ValType::Simd256,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::SimdReduce { dst, elem, .. }
                    | SsaInst::SimdExtractLane { dst, elem, .. } => {
                        let ty = match elem {
                            SimdElem::F64 => ValType::Float64,
                            _ => ValType::Scalar,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::SimdStore { .. } => {}
                    SsaInst::ApplyClosure { dst, closure, args } => {
                        // With fewer or more arguments, the result is not that of the function.
                        let ty = match closure_origins.get(*closure).copied() {
                            Some(ValOrigin::One(cid)) if closure_arity[cid] == Some(args.len()) => {
                                let rt = func_ret_types[cid];
                                if is_raw_val_type(rt) {
                                    ValType::Unknown
                                } else {
                                    rt
                                }
                            }
                            _ => ValType::Unknown,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::ApplyClosureStep { dst, .. } | SsaInst::ApplyBounce { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                    }
                    SsaInst::Copy { dst, src } => {
                        let incoming = types.get(*src).copied().flatten();
                        changed |= update_vreg_type(&mut types, *dst, incoming);
                        if let Some(&s_t) = thunk_origins.get(*src)
                            && let Some(d_t) = thunk_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*d_t, s_t);
                            if next != *d_t {
                                *d_t = next;
                                changed = true;
                            }
                        }
                        if let Some(&s_c) = closure_origins.get(*src)
                            && let Some(d_c) = closure_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*d_c, s_c);
                            if next != *d_c {
                                *d_c = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } => {
                        let t_ty = types.get(*then_val).copied().flatten();
                        let e_ty = types.get(*else_val).copied().flatten();
                        let joined = join_val_type(t_ty, e_ty);
                        changed |= update_vreg_type(&mut types, *dst, joined);
                        if let (Some(&ta), Some(&ea)) =
                            (thunk_origins.get(*then_val), thunk_origins.get(*else_val))
                            && let Some(slot) = thunk_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*slot, ValOrigin::join(ta, ea));
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                        if let (Some(&ta), Some(&ea)) = (
                            closure_origins.get(*then_val),
                            closure_origins.get(*else_val),
                        ) && let Some(slot) = closure_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*slot, ValOrigin::join(ta, ea));
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Dup { .. }
                    | SsaInst::Drop { .. }
                    | SsaInst::StoreField { .. }
                    | SsaInst::MakeImmortal { .. }
                    | SsaInst::MakeCyclic { .. }
                    | SsaInst::ExcThrow { .. }
                    | SsaInst::Safepoint => {}
                    SsaInst::ThunkYield { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Unknown));
                    }
                }
            }
            match &bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(target_bb) = func.blocks.get(*target) {
                        for (&p, &a) in target_bb.params.iter().zip(args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                            if let Some(&st) = thunk_origins.get(a)
                                && let Some(dt) = thunk_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dt, st);
                                if next != *dt {
                                    *dt = next;
                                    changed = true;
                                }
                            }
                            if let Some(&sc) = closure_origins.get(a)
                                && let Some(dc) = closure_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dc, sc);
                                if next != *dc {
                                    *dc = next;
                                    changed = true;
                                }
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
                    if let Some(target_bb) = func.blocks.get(*then_target) {
                        for (&p, &a) in target_bb.params.iter().zip(then_args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                            if let Some(&st) = thunk_origins.get(a)
                                && let Some(dt) = thunk_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dt, st);
                                if next != *dt {
                                    *dt = next;
                                    changed = true;
                                }
                            }
                            if let Some(&sc) = closure_origins.get(a)
                                && let Some(dc) = closure_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dc, sc);
                                if next != *dc {
                                    *dc = next;
                                    changed = true;
                                }
                            }
                        }
                    }
                    if let Some(target_bb) = func.blocks.get(*else_target) {
                        for (&p, &a) in target_bb.params.iter().zip(else_args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                            if let Some(&st) = thunk_origins.get(a)
                                && let Some(dt) = thunk_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dt, st);
                                if next != *dt {
                                    *dt = next;
                                    changed = true;
                                }
                            }
                            if let Some(&sc) = closure_origins.get(a)
                                && let Some(dc) = closure_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dc, sc);
                                if next != *dc {
                                    *dc = next;
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                SsaTerm::TailCall { .. }
                | SsaTerm::TailApplyClosure { .. }
                | SsaTerm::Return { .. }
                | SsaTerm::Trap
                | SsaTerm::RuntimeFail { .. } => {}
            }
        }
        if !changed {
            break;
        }
    }

    func.vreg_types = types
        .into_iter()
        .map(|t| t.unwrap_or(ValType::Unknown))
        .collect();
    thunk_origins
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The type of the argument moves down the whole chain, and the return type comes back up.
    #[test]
    fn types_cross_a_long_call_chain() {
        const STEPS: usize = 3000;
        let funcs = (0..STEPS)
            .map(|i| {
                let mut insts = Vec::new();
                if i == 0 {
                    insts.push(SsaInst::ConstInt { dst: 1, val: 7 });
                }
                let term = if i + 1 < STEPS {
                    insts.push(SsaInst::Call {
                        dst: 2,
                        func: format!("f{}", i + 1),
                        args: vec![usize::from(i == 0)],
                    });
                    SsaTerm::Return { val: 2 }
                } else {
                    SsaTerm::Return { val: 0 }
                };
                SsaFunc {
                    name: format!("f{i}"),
                    is_pub: i == 0,
                    params: vec![0],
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
                    num_vregs: 3,
                    vreg_types: vec![ValType::Unknown; 3],
                    ret_type: ValType::Unknown,
                    purity: Purity::TotalPure,
                }
            })
            .collect();
        let mut program = SsaProgram {
            closure_cycles: Default::default(),
            funcs,
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
            reachable_ctors: None,
            origins: Vec::new(),
            thunk_origins: BTreeMap::new(),
            cafs: Vec::new(),
        };
        infer_vreg_types(&mut program, &mut OptimizationStats::default());
        assert_eq!(program.funcs[0].vreg_types[2], ValType::Scalar);
        for f in &program.funcs[1..] {
            assert_eq!(f.vreg_types[0], ValType::Scalar, "{}", f.name);
            assert_eq!(f.ret_type, ValType::Scalar, "{}", f.name);
        }
    }

    /// A function without parameters that is one block.
    fn thunk_code(name: &str, insts: Vec<SsaInst>, val: VReg, num_vregs: usize) -> SsaFunc {
        SsaFunc {
            name: name.to_owned(),
            is_pub: false,
            params: Vec::new(),
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts,
                term: SsaTerm::Return { val },
            }],
            num_vregs,
            vreg_types: vec![ValType::Unknown; num_vregs],
            ret_type: ValType::Unknown,
            purity: Purity::TotalPure,
        }
    }

    /// The type of `Force` on a thunk of `outer`, whose code calls the function `result`.
    fn forced_type(result: SsaFunc, rest: Vec<SsaFunc>) -> ValType {
        let start = thunk_code(
            "start",
            vec![
                SsaInst::AllocThunk {
                    dst: 0,
                    func: "outer".to_owned(),
                    captures: Vec::new(),
                    result_traced: true,
                },
                SsaInst::Force { dst: 1, src: 0 },
            ],
            1,
            2,
        );
        let outer = thunk_code(
            "outer",
            vec![SsaInst::Call {
                dst: 0,
                func: result.name.clone(),
                args: Vec::new(),
            }],
            0,
            1,
        );
        let mut funcs = vec![start, outer, result];
        funcs.extend(rest);
        let mut program = SsaProgram {
            closure_cycles: Default::default(),
            funcs,
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
            reachable_ctors: None,
            origins: Vec::new(),
            thunk_origins: BTreeMap::new(),
            cafs: Vec::new(),
        };
        // The second run starts with the return types that the first one found.
        infer_vreg_types(&mut program, &mut OptimizationStats::default());
        let first = program.funcs[0].vreg_types[1];
        infer_vreg_types(&mut program, &mut OptimizationStats::default());
        assert_eq!(program.funcs[0].vreg_types[1], first);
        assert_eq!(program.funcs[1].ret_type, ValType::HeapPtr);
        first
    }

    /// `Force` evaluates the thunk that a thunk returns, which can give an immediate value.
    #[test]
    fn forcing_a_thunk_that_returns_a_thunk_has_an_unknown_type() {
        let returns_thunk = thunk_code(
            "result",
            vec![SsaInst::AllocThunk {
                dst: 0,
                func: "value".to_owned(),
                captures: Vec::new(),
                result_traced: true,
            }],
            0,
            1,
        );
        let value = thunk_code(
            "value",
            vec![SsaInst::ConstTaggedInt {
                dst: 0,
                raw_bits: 195,
            }],
            0,
            1,
        );
        assert_eq!(forced_type(returns_thunk, vec![value]), ValType::Unknown);
    }

    /// A thunk whose code returns an evaluated heap value keeps the type (ADR 0149).
    #[test]
    fn forcing_a_thunk_that_returns_a_string_gives_a_pointer() {
        let returns_string = thunk_code(
            "result",
            vec![SsaInst::ConstStr {
                dst: 0,
                text: "a".to_owned(),
            }],
            0,
            1,
        );
        assert_eq!(forced_type(returns_string, Vec::new()), ValType::HeapPtr);
    }

    fn typed_func(
        name: &str,
        params: Vec<VReg>,
        num_vregs: usize,
        blocks: Vec<SsaBlock>,
    ) -> SsaFunc {
        SsaFunc {
            name: name.to_owned(),
            is_pub: name == "start",
            params,
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks,
            num_vregs,
            vreg_types: vec![ValType::Unknown; num_vregs],
            ret_type: ValType::Unknown,
            purity: Purity::TotalPure,
        }
    }

    fn block(id: usize, params: Vec<VReg>, insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
        SsaBlock {
            id,
            params,
            insts,
            term,
        }
    }

    fn one_block(insts: Vec<SsaInst>, val: VReg) -> Vec<SsaBlock> {
        vec![block(0, Vec::new(), insts, SsaTerm::Return { val })]
    }

    fn int(dst: VReg) -> SsaInst {
        SsaInst::ConstTaggedInt { dst, raw_bits: 3 }
    }

    fn string(dst: VReg) -> SsaInst {
        SsaInst::ConstStr {
            dst,
            text: "s".to_owned(),
        }
    }

    fn closure(dst: VReg, func: &str, captures: Vec<VReg>) -> SsaInst {
        SsaInst::MakeClosure {
            dst,
            func: func.to_owned(),
            captures,
        }
    }

    fn apply(dst: VReg, closure: VReg, args: Vec<VReg>) -> SsaInst {
        SsaInst::ApplyClosure { dst, closure, args }
    }

    fn inferred(funcs: Vec<SsaFunc>) -> Vec<SsaFunc> {
        let mut program = SsaProgram {
            closure_cycles: Default::default(),
            funcs,
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
            reachable_ctors: None,
            origins: Vec::new(),
            thunk_origins: BTreeMap::new(),
            cafs: Vec::new(),
        };
        infer_vreg_types(&mut program, &mut OptimizationStats::default());
        program.funcs
    }

    /// The captured values come before the arguments in the parameters of the function.
    #[test]
    fn arguments_of_a_closure_follow_its_captures() {
        let funcs = inferred(vec![
            typed_func(
                "start",
                Vec::new(),
                4,
                one_block(
                    vec![
                        int(0),
                        string(1),
                        closure(2, "lam", vec![0]),
                        apply(3, 2, vec![1]),
                    ],
                    3,
                ),
            ),
            typed_func("lam", vec![0, 1], 2, one_block(Vec::new(), 1)),
        ]);
        assert_eq!(funcs[1].vreg_types[0], ValType::Unknown);
        assert_eq!(funcs[1].vreg_types[1], ValType::HeapPtr);
    }

    /// The rest of the arguments of a partial application come from a call that is not seen.
    #[test]
    fn a_partial_application_leaves_the_other_parameters_unknown() {
        let funcs = inferred(vec![
            typed_func(
                "start",
                Vec::new(),
                6,
                one_block(
                    vec![
                        int(0),
                        string(1),
                        closure(2, "lam", Vec::new()),
                        apply(3, 2, vec![1, 1]),
                        apply(4, 2, vec![1]),
                        apply(5, 4, vec![0]),
                    ],
                    5,
                ),
            ),
            typed_func("lam", vec![0, 1], 2, one_block(Vec::new(), 1)),
        ]);
        assert_eq!(funcs[1].vreg_types[0], ValType::HeapPtr);
        assert_eq!(funcs[1].vreg_types[1], ValType::Unknown);
    }

    /// A closure that another closure captures is called where its origin is not known.
    #[test]
    fn a_captured_closure_escapes() {
        let funcs = inferred(vec![
            typed_func(
                "start",
                Vec::new(),
                5,
                one_block(
                    vec![
                        string(0),
                        closure(1, "lam", Vec::new()),
                        apply(2, 1, vec![0]),
                        closure(3, "outer", vec![1]),
                        apply(4, 3, vec![0]),
                    ],
                    4,
                ),
            ),
            typed_func(
                "outer",
                vec![0, 1],
                4,
                one_block(vec![int(2), apply(3, 0, vec![2])], 3),
            ),
            typed_func("lam", vec![0], 1, one_block(Vec::new(), 0)),
        ]);
        assert_eq!(funcs[2].vreg_types[0], ValType::Unknown);
    }

    /// Two closures that meet in one register are called where neither is known.
    #[test]
    fn closures_that_meet_in_one_register_escape() {
        let funcs = inferred(vec![
            typed_func(
                "start",
                vec![7],
                8,
                vec![
                    block(
                        0,
                        Vec::new(),
                        vec![
                            string(0),
                            int(1),
                            closure(2, "a", Vec::new()),
                            closure(3, "b", Vec::new()),
                            apply(4, 2, vec![0]),
                        ],
                        SsaTerm::CondBr {
                            cond: 7,
                            then_target: 1,
                            then_args: vec![2],
                            else_target: 1,
                            else_args: vec![3],
                        },
                    ),
                    block(
                        1,
                        vec![5],
                        vec![apply(6, 5, vec![1])],
                        SsaTerm::Return { val: 6 },
                    ),
                ],
            ),
            typed_func("a", vec![0], 1, one_block(Vec::new(), 0)),
            typed_func("b", vec![0], 1, one_block(Vec::new(), 0)),
        ]);
        assert_eq!(funcs[1].vreg_types[0], ValType::Unknown);
    }

    /// `f x y` with a function of one parameter returns what the closure returned by `f x` does.
    #[test]
    fn a_call_with_too_many_arguments_has_an_unknown_type() {
        let funcs = inferred(vec![
            typed_func(
                "start",
                Vec::new(),
                3,
                one_block(
                    vec![
                        int(0),
                        closure(1, "outer", Vec::new()),
                        apply(2, 1, vec![0, 0]),
                    ],
                    2,
                ),
            ),
            typed_func(
                "outer",
                vec![0],
                2,
                one_block(vec![closure(1, "inner", vec![0])], 1),
            ),
            typed_func("inner", vec![0, 1], 2, one_block(Vec::new(), 1)),
        ]);
        assert_eq!(funcs[0].vreg_types[2], ValType::Unknown);
    }

    /// A register that is either a known closure or the result of a call has no known origin.
    #[test]
    fn an_unknown_closure_hides_the_known_one_it_meets() {
        let funcs = inferred(vec![
            typed_func(
                "start",
                vec![4, 6],
                7,
                vec![
                    block(
                        0,
                        Vec::new(),
                        vec![int(0), closure(1, "lam", Vec::new()), apply(5, 6, vec![0])],
                        SsaTerm::CondBr {
                            cond: 4,
                            then_target: 1,
                            then_args: vec![1],
                            else_target: 1,
                            else_args: vec![5],
                        },
                    ),
                    block(
                        1,
                        vec![2],
                        vec![apply(3, 2, vec![0])],
                        SsaTerm::Return { val: 3 },
                    ),
                ],
            ),
            typed_func("lam", vec![0], 2, one_block(vec![string(1)], 1)),
        ]);
        assert_eq!(funcs[1].ret_type, ValType::HeapPtr);
        assert_eq!(funcs[0].vreg_types[3], ValType::Unknown);
    }

    /// Forcing a register that is either a constructor or the result of a call can give an integer.
    #[test]
    fn forcing_a_value_of_mixed_origin_has_an_unknown_type() {
        let funcs = inferred(vec![typed_func(
            "start",
            vec![4, 5],
            6,
            vec![
                block(
                    0,
                    Vec::new(),
                    vec![string(0), apply(1, 5, vec![0])],
                    SsaTerm::CondBr {
                        cond: 4,
                        then_target: 1,
                        then_args: vec![0],
                        else_target: 1,
                        else_args: vec![1],
                    },
                ),
                block(
                    1,
                    vec![2],
                    vec![SsaInst::Force { dst: 3, src: 2 }],
                    SsaTerm::Return { val: 3 },
                ),
            ],
        )]);
        assert_eq!(funcs[0].vreg_types[3], ValType::Unknown);
    }
}
