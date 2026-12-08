use crate::TargetTriple;
use crate::builtins::{CtorInfo, ValType};
use crate::mcore::{
    CoreExpr, CoreFunc, CoreHostEffect, CoreProgram, LowerError, OptimizationStats, PrimOp, Purity,
};
use crate::wasm::TailCallMode;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub type BlockId = usize;
pub type VReg = usize;

pub const TAG_TRAMP_DONE: u32 = 0x5452_444E;
pub const TAG_TRAMP_MORE: u32 = 0x5452_4D52;
pub const TAG_TRAMP_PACK: u32 = 0x5452_504B;
pub const TAG_HOST_OPAQUE: u32 = 0x484F_5051; // "HOPQ"
pub const TAG_BIGINT: u32 = 0x4249_4E54; // "BINT"

#[derive(Debug, Clone)]
pub struct SsaProgram {
    pub funcs: Vec<SsaFunc>,
    pub ctors: BTreeMap<String, CtorInfo>,
    pub host_effects: Vec<CoreHostEffect>,
}

#[derive(Debug, Clone)]
pub struct SsaFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<VReg>,
    pub borrowed_params: BTreeSet<usize>,
    pub returns_bounce: bool,
    pub step_func: Option<String>,
    pub blocks: Vec<SsaBlock>,
    pub num_vregs: usize,
    pub vreg_types: Vec<ValType>,
    pub ret_type: ValType,
    pub purity: Purity,
}

#[derive(Debug, Clone)]
pub struct SsaBlock {
    pub id: BlockId,
    pub params: Vec<VReg>,
    pub insts: Vec<SsaInst>,
    pub term: SsaTerm,
}

#[derive(Debug, Clone)]
pub enum SsaInst {
    ConstInt {
        dst: VReg,
        val: i64,
    },
    ConstBool {
        dst: VReg,
        val: bool,
    },
    ConstStr {
        dst: VReg,
        text: String,
    },
    HostOpaqueLit {
        dst: VReg,
        type_tag: String,
        handle: u64,
    },
    BigIntLit {
        dst: VReg,
        neg: bool,
        words: Vec<u64>,
    },
    BinOp {
        dst: VReg,
        op: PrimOp,
        lhs: VReg,
        rhs: VReg,
    },
    UnOp {
        dst: VReg,
        op: PrimOp,
        arg: VReg,
    },
    Select {
        dst: VReg,
        cond: VReg,
        then_val: VReg,
        else_val: VReg,
    },
    AllocCon {
        dst: VReg,
        tag: u32,
        fields: Vec<VReg>,
    },
    DropReuse {
        dst_token: VReg,
        src: VReg,
        arity: usize,
    },
    AllocReuse {
        dst: VReg,
        token: VReg,
        tag: u32,
        fields: Vec<VReg>,
    },
    Dup {
        src: VReg,
    },
    Drop {
        src: VReg,
    },
    LoadTag {
        dst: VReg,
        src: VReg,
    },
    LoadField {
        dst: VReg,
        src: VReg,
        index: usize,
    },
    StoreField {
        obj: VReg,
        byte_offset: usize,
        val: VReg,
    },
    MakeImmortal {
        obj: VReg,
    },
    Call {
        dst: VReg,
        func: String,
        args: Vec<VReg>,
    },
    MakeClosure {
        dst: VReg,
        func: String,
        captures: Vec<VReg>,
    },
    ClosureFlags {
        dst: VReg,
        closure: VReg,
    },
    ApplyClosure {
        dst: VReg,
        closure: VReg,
        args: Vec<VReg>,
    },
    ApplyClosureStep {
        dst: VReg,
        closure: VReg,
        args: Vec<VReg>,
    },
    Builtin {
        dst: VReg,
        name: String,
        args: Vec<VReg>,
    },
    HostCall {
        dst: VReg,
        eff: Option<String>,
        op: String,
        import_module: Option<String>,
        import_name: Option<String>,
        args: Vec<VReg>,
        arg_types: Vec<ValType>,
        ret_type: ValType,
        purity: Purity,
        metered: bool,
    },
    Copy {
        dst: VReg,
        src: VReg,
    },
}

#[derive(Debug, Clone)]
pub enum SsaTerm {
    Br {
        target: BlockId,
        args: Vec<VReg>,
    },
    CondBr {
        cond: VReg,
        then_target: BlockId,
        then_args: Vec<VReg>,
        else_target: BlockId,
        else_args: Vec<VReg>,
    },
    TailCall {
        func: String,
        args: Vec<VReg>,
    },
    TailApplyClosure {
        closure: VReg,
        args: Vec<VReg>,
    },
    Return {
        val: VReg,
    },
    Trap,
}

impl fmt::Display for SsaProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for func in &self.funcs {
            let params: Vec<String> = func.params.iter().map(|r| format!("v{r}")).collect();
            let vtypes: Vec<String> = func
                .vreg_types
                .iter()
                .enumerate()
                .map(|(i, t)| format!("v{i}:{t:?}"))
                .collect();
            writeln!(
                f,
                "ssa fn {}({}) -> {:?} [{}] {{",
                func.name,
                params.join(", "),
                func.ret_type,
                vtypes.join(", ")
            )?;
            for bb in &func.blocks {
                let bparams: Vec<String> = bb.params.iter().map(|r| format!("v{r}")).collect();
                writeln!(f, "  bb{}({}):", bb.id, bparams.join(", "))?;
                for inst in &bb.insts {
                    writeln!(f, "    {inst:?}")?;
                }
                writeln!(f, "    {:?}", bb.term)?;
            }
            writeln!(f, "}}")?;
        }
        Ok(())
    }
}

pub fn lower_to_ssa(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
) -> Result<SsaProgram, LowerError> {
    let mut func_arities = BTreeMap::new();
    let mut zero_arity_funcs = BTreeSet::new();
    let mut func_purities = BTreeMap::new();
    for f in &core.funcs {
        func_arities.insert(f.name.clone(), f.params.len());
        func_purities.insert(f.name.clone(), f.purity);
        if f.params.is_empty() {
            zero_arity_funcs.insert(f.name.clone());
        }
    }

    let mut ssa_funcs = Vec::with_capacity(core.funcs.len());
    for func in &core.funcs {
        let mut ssa = lower_func(
            func,
            &core.ctors,
            &core.host_effects,
            &zero_arity_funcs,
            &func_arities,
            stats,
        )?;
        if optimize {
            if_convert_diamonds(&mut ssa, stats);
            licm_ssa(&mut ssa, stats);
            cse_ssa(&mut ssa, &func_purities, stats);
        }
        ssa_funcs.push(ssa);
    }
    let mut program = SsaProgram {
        funcs: ssa_funcs,
        ctors: core.ctors.clone(),
        host_effects: core.host_effects.clone(),
    };
    infer_vreg_types(&mut program, stats);
    Ok(program)
}

struct FuncBuilder<'a> {
    func_name: &'a str,
    ctors: &'a BTreeMap<String, CtorInfo>,
    host_effects: &'a [CoreHostEffect],
    zero_arity_funcs: &'a BTreeSet<String>,
    func_arities: &'a BTreeMap<String, usize>,
    next_vreg: usize,
    seed_vreg_types: Vec<Option<ValType>>,
    blocks: Vec<SsaBlock>,
    cur_bb: BlockId,
    loop_header: Option<BlockId>,
    joins: BTreeMap<String, BlockId>,
    stats: &'a mut OptimizationStats,
}

impl<'a> FuncBuilder<'a> {
    fn fresh_vreg(&mut self) -> VReg {
        let r = self.next_vreg;
        self.next_vreg += 1;
        self.seed_vreg_types.push(None);
        r
    }

    fn set_seed_type(&mut self, reg: VReg, ty: ValType) {
        if reg >= self.seed_vreg_types.len() {
            self.seed_vreg_types.resize(reg + 1, None);
        }
        self.seed_vreg_types[reg] = Some(ty);
    }

    fn new_block(&mut self, params: Vec<VReg>) -> BlockId {
        let id = self.blocks.len();
        self.blocks.push(SsaBlock {
            id,
            params,
            insts: Vec::new(),
            term: SsaTerm::Trap,
        });
        id
    }

    fn emit(&mut self, inst: SsaInst) {
        self.blocks[self.cur_bb].insts.push(inst);
    }

    fn set_term(&mut self, term: SsaTerm) {
        self.blocks[self.cur_bb].term = term;
    }
}

fn lower_func(
    func: &CoreFunc,
    ctors: &BTreeMap<String, CtorInfo>,
    host_effects: &[CoreHostEffect],
    zero_arity_funcs: &BTreeSet<String>,
    func_arities: &BTreeMap<String, usize>,
    stats: &mut OptimizationStats,
) -> Result<SsaFunc, LowerError> {
    let has_self_tail = contains_self_tail_call(&func.body, &func.name, func.params.len());
    let mut builder = FuncBuilder {
        func_name: &func.name,
        ctors,
        host_effects,
        zero_arity_funcs,
        func_arities,
        next_vreg: 0,
        seed_vreg_types: Vec::new(),
        blocks: Vec::new(),
        cur_bb: 0,
        loop_header: None,
        joins: BTreeMap::new(),
        stats,
    };

    let mut params = Vec::with_capacity(func.params.len());
    let mut env = BTreeMap::new();
    for (idx, p) in func.params.iter().enumerate() {
        let r = builder.fresh_vreg();
        let pty = func
            .param_types
            .get(idx)
            .copied()
            .unwrap_or(ValType::Unknown);
        builder.set_seed_type(r, pty);
        params.push(r);
        env.insert(p.clone(), r);
    }

    let entry = builder.new_block(Vec::new());
    builder.cur_bb = entry;

    if has_self_tail {
        let mut loop_params = Vec::with_capacity(func.params.len());
        let mut loop_env = BTreeMap::new();
        for (idx, p) in func.params.iter().enumerate() {
            let lr = builder.fresh_vreg();
            let pty = func
                .param_types
                .get(idx)
                .copied()
                .unwrap_or(ValType::Unknown);
            builder.set_seed_type(lr, pty);
            loop_params.push(lr);
            loop_env.insert(p.clone(), lr);
        }
        let header = builder.new_block(loop_params);
        builder.set_term(SsaTerm::Br {
            target: header,
            args: params.clone(),
        });
        builder.cur_bb = header;
        builder.loop_header = Some(header);
        builder.stats.loops_lowered += 1;
        lower_tail_expr(&mut builder, &func.body, &loop_env, None)?;
    } else {
        lower_tail_expr(&mut builder, &func.body, &env, None)?;
    }

    let mut borrowed_params = BTreeSet::new();
    for (idx, &r) in params.iter().enumerate() {
        if !is_vreg_reused(&builder.blocks, r) {
            borrowed_params.insert(idx);
        }
    }

    let mut vreg_types = vec![ValType::Unknown; builder.next_vreg];
    for (idx, seed) in builder.seed_vreg_types.into_iter().enumerate() {
        if let Some(ty) = seed
            && idx < vreg_types.len()
        {
            vreg_types[idx] = ty;
        }
    }

    Ok(SsaFunc {
        name: func.name.clone(),
        is_pub: func.is_pub,
        params,
        borrowed_params,
        returns_bounce: false,
        step_func: None,
        blocks: builder.blocks,
        num_vregs: builder.next_vreg,
        vreg_types,
        ret_type: func.ret_type,
        purity: func.purity,
    })
}

fn is_vreg_reused(blocks: &[SsaBlock], reg: VReg) -> bool {
    blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::DropReuse { src, .. } if *src == reg))
    })
}

fn contains_self_tail_call(expr: &CoreExpr, func_name: &str, expected_arity: usize) -> bool {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => *is_tail && func == func_name && args.len() == expected_arity,
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::Assume { body, .. } => contains_self_tail_call(body, func_name, expected_arity),
        CoreExpr::If {
            then_br, else_br, ..
        } => {
            contains_self_tail_call(then_br, func_name, expected_arity)
                || contains_self_tail_call(else_br, func_name, expected_arity)
        }
        CoreExpr::Case { alts, default, .. } => {
            alts.iter()
                .any(|a| contains_self_tail_call(&a.body, func_name, expected_arity))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_self_tail_call(d, func_name, expected_arity))
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_self_tail_call(body, func_name, expected_arity)
                || contains_self_tail_call(cont, func_name, expected_arity)
        }
        _ => false,
    }
}

fn lower_tail_expr(
    b: &mut FuncBuilder<'_>,
    expr: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    mut reuse_token: Option<(VReg, usize)>,
) -> Result<(), LowerError> {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail: true,
        } => {
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut reuse_token, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            if func == b.func_name
                && let Some(header) = b.loop_header
                && arg_regs.len() == b.blocks[header].params.len()
            {
                b.set_term(SsaTerm::Br {
                    target: header,
                    args: arg_regs,
                });
                return Ok(());
            }
            b.stats.tail_calls_emitted += 1;
            b.set_term(SsaTerm::TailCall {
                func: func.clone(),
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail: true,
        } => {
            let c_reg = lower_val_expr(b, closure, env, None)?;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut reuse_token, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            b.set_term(SsaTerm::TailApplyClosure {
                closure: c_reg,
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_reg = lower_val_expr(b, cond, env, None)?;
            let then_bb = b.new_block(Vec::new());
            let else_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::CondBr {
                cond: c_reg,
                then_target: then_bb,
                then_args: Vec::new(),
                else_target: else_bb,
                else_args: Vec::new(),
            });
            b.cur_bb = then_bb;
            lower_tail_expr(b, then_br, env, reuse_token)?;
            b.cur_bb = else_bb;
            lower_tail_expr(b, else_br, env, reuse_token)?;
            Ok(())
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let val_tok = take_matching_reuse(&mut reuse_token, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(name.clone(), v_reg);
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            if occurs_in(name, value)
                && let Some(next_env) = try_lower_cyclic_thunk(b, name, value, env)?
            {
                return lower_tail_expr(b, body, &next_env, reuse_token);
            }
            let val_tok = take_matching_reuse(&mut reuse_token, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(name.clone(), v_reg);
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::Assume { body, .. } => lower_tail_expr(b, body, env, reuse_token),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_regs = Vec::with_capacity(params.len());
            let mut j_env = env.clone();
            for p in params {
                let r = b.fresh_vreg();
                j_regs.push(r);
                j_env.insert(p.clone(), r);
            }
            let j_bb = b.new_block(j_regs);
            b.joins.insert(name.clone(), j_bb);
            let saved = b.cur_bb;
            b.cur_bb = j_bb;
            lower_tail_expr(b, body, &j_env, None)?;
            b.cur_bb = saved;
            lower_tail_expr(b, cont, env, reuse_token)
        }
        CoreExpr::Jump { name, args } => {
            let Some(j_bb) = b.joins.get(name).copied() else {
                return Err(LowerError::new(format!("unknown join point '{name}'")));
            };
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            b.set_term(SsaTerm::Br {
                target: j_bb,
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s_reg = lower_val_expr(b, scrutinee, env, None)?;
            let tag_reg = b.fresh_vreg();
            b.emit(SsaInst::LoadTag {
                dst: tag_reg,
                src: s_reg,
            });
            let mut cur_bb = b.cur_bb;
            for alt in alts {
                let alt_bb = b.new_block(Vec::new());
                let next_bb = b.new_block(Vec::new());
                let expected_tag = b.fresh_vreg();
                let cond_reg = b.fresh_vreg();
                b.cur_bb = cur_bb;
                b.emit(SsaInst::ConstInt {
                    dst: expected_tag,
                    val: alt.tag as i64,
                });
                b.emit(SsaInst::BinOp {
                    dst: cond_reg,
                    op: PrimOp::Eq,
                    lhs: tag_reg,
                    rhs: expected_tag,
                });
                b.set_term(SsaTerm::CondBr {
                    cond: cond_reg,
                    then_target: alt_bb,
                    then_args: Vec::new(),
                    else_target: next_bb,
                    else_args: Vec::new(),
                });

                b.cur_bb = alt_bb;
                let mut alt_env = env.clone();
                let ctor_fields = b.ctors.get(&alt.ctor_name).map(|c| &c.field_types);
                for (idx, binding) in alt.bindings.iter().enumerate() {
                    let f_reg = b.fresh_vreg();
                    let field_ty = ctor_fields
                        .and_then(|ft| ft.get(idx))
                        .copied()
                        .unwrap_or(ValType::Unknown);
                    b.set_seed_type(f_reg, field_ty);
                    b.emit(SsaInst::LoadField {
                        dst: f_reg,
                        src: s_reg,
                        index: idx,
                    });
                    alt_env.insert(binding.clone(), f_reg);
                }
                let scrut_reused = is_scrutinee_reused(s_reg, env, &alt.bindings, &alt.body);
                let reuse = if scrut_reused {
                    None
                } else {
                    maybe_emit_reuse(b, s_reg, alt.bindings.len(), &alt.body)
                };
                lower_tail_expr(b, &alt.body, &alt_env, reuse)?;
                cur_bb = next_bb;
            }

            b.cur_bb = cur_bb;
            if let Some(def) = default {
                lower_tail_expr(b, def, env, reuse_token)?;
            } else {
                let zero = b.fresh_vreg();
                b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
                b.set_term(SsaTerm::Return { val: zero });
            }
            Ok(())
        }
        other => {
            let val = lower_val_expr(b, other, env, reuse_token)?;
            b.set_term(SsaTerm::Return { val });
            Ok(())
        }
    }
}

fn take_matching_reuse(
    reuse_token: &mut Option<(VReg, usize)>,
    expr: &CoreExpr,
) -> Option<(VReg, usize)> {
    if let Some((_, arity)) = *reuse_token
        && contains_matching_alloc(expr, arity)
    {
        reuse_token.take()
    } else {
        None
    }
}

fn is_scrutinee_reused(
    s_reg: VReg,
    env: &BTreeMap<String, VReg>,
    bindings: &[String],
    body: &CoreExpr,
) -> bool {
    env.iter().any(|(name, &reg)| {
        reg == s_reg && !bindings.iter().any(|b| b == name) && occurs_in(name, body)
    })
}

fn occurs_in(target: &str, expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(n) => n == target,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            occurs_in(target, e)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => occurs_in(target, value) || (name != target && occurs_in(target, body)),
        CoreExpr::LetThunk {
            name, value, body, ..
        } => name != target && (occurs_in(target, value) || occurs_in(target, body)),
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            (!params.iter().any(|p| p == target) && occurs_in(target, body))
                || occurs_in(target, cont)
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().any(|a| occurs_in(target, a)),
        CoreExpr::CallClosure { closure, args, .. } => {
            occurs_in(target, closure) || args.iter().any(|a| occurs_in(target, a))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => occurs_in(target, cond) || occurs_in(target, then_br) || occurs_in(target, else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            occurs_in(target, scrutinee)
                || alts
                    .iter()
                    .any(|a| !a.bindings.iter().any(|b| b == target) && occurs_in(target, &a.body))
                || default.as_deref().is_some_and(|d| occurs_in(target, d))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            occurs_in(target, body)
                || handlers
                    .iter()
                    .any(|h| !h.params.iter().any(|p| p == target) && occurs_in(target, &h.body))
                || ret
                    .as_ref()
                    .is_some_and(|(v, r)| v != target && occurs_in(target, r))
        }
        _ => false,
    }
}

fn try_lower_cyclic_thunk(
    b: &mut FuncBuilder<'_>,
    name: &str,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
) -> Result<Option<BTreeMap<String, VReg>>, LowerError> {
    let (exprs, base_offset, is_con, tag, func_name) = match value {
        CoreExpr::MakeCon { tag, fields, .. } => (fields.as_slice(), 16usize, true, *tag, ""),
        CoreExpr::Closure { func, captures } => {
            (captures.as_slice(), 24usize, false, 0, func.as_str())
        }
        _ => return Ok(None),
    };

    let zero = b.fresh_vreg();
    b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
    let cell = b.fresh_vreg();
    b.set_seed_type(cell, ValType::HeapPtr);
    let placeholders = vec![zero; exprs.len()];
    if is_con {
        b.emit(SsaInst::AllocCon {
            dst: cell,
            tag,
            fields: placeholders,
        });
    } else {
        b.emit(SsaInst::MakeClosure {
            dst: cell,
            func: func_name.to_owned(),
            captures: placeholders,
        });
    }
    b.emit(SsaInst::MakeImmortal { obj: cell });

    let mut next_env = env.clone();
    next_env.insert(name.to_owned(), cell);
    for (idx, expr) in exprs.iter().enumerate() {
        let reg = lower_val_expr(b, expr, &next_env, None)?;
        b.emit(SsaInst::StoreField {
            obj: cell,
            byte_offset: base_offset + idx * 8,
            val: reg,
        });
    }
    Ok(Some(next_env))
}

fn maybe_emit_reuse(
    b: &mut FuncBuilder<'_>,
    scrut_reg: VReg,
    arity: usize,
    body: &CoreExpr,
) -> Option<(VReg, usize)> {
    if arity > 0 && contains_matching_alloc(body, arity) {
        let tok = b.fresh_vreg();
        b.emit(SsaInst::DropReuse {
            dst_token: tok,
            src: scrut_reg,
            arity,
        });
        Some((tok, arity))
    } else {
        None
    }
}

fn contains_matching_alloc(expr: &CoreExpr, arity: usize) -> bool {
    match expr {
        CoreExpr::MakeCon { fields, .. } => fields.len() <= arity && !fields.is_empty(),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_matching_alloc(value, arity) || contains_matching_alloc(body, arity)
        }
        CoreExpr::Force(inner) | CoreExpr::Assume { body: inner, .. } => {
            contains_matching_alloc(inner, arity)
        }
        CoreExpr::If {
            then_br, else_br, ..
        } => contains_matching_alloc(then_br, arity) || contains_matching_alloc(else_br, arity),
        CoreExpr::App { args, .. } | CoreExpr::CallClosure { args, .. } => {
            args.iter().any(|a| contains_matching_alloc(a, arity))
        }
        _ => false,
    }
}

fn lower_val_expr(
    b: &mut FuncBuilder<'_>,
    expr: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    reuse_token: Option<(VReg, usize)>,
) -> Result<VReg, LowerError> {
    match expr {
        CoreExpr::Var(name) => {
            if let Some(&r) = env.get(name) {
                Ok(r)
            } else if b.zero_arity_funcs.contains(name) {
                let dst = b.fresh_vreg();
                b.emit(SsaInst::Call {
                    dst,
                    func: name.clone(),
                    args: Vec::new(),
                });
                Ok(dst)
            } else if b.func_arities.get(name).is_some_and(|&a| a > 0) {
                let dst = b.fresh_vreg();
                b.emit(SsaInst::MakeClosure {
                    dst,
                    func: name.clone(),
                    captures: Vec::new(),
                });
                Ok(dst)
            } else {
                Err(LowerError::new(format!("unbound variable '{name}'")))
            }
        }
        CoreExpr::IntLit(v) => {
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ConstInt { dst, val: *v });
            Ok(dst)
        }
        CoreExpr::BoolLit(v) => {
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ConstBool { dst, val: *v });
            Ok(dst)
        }
        CoreExpr::StrLit(s) => {
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ConstStr {
                dst,
                text: s.clone(),
            });
            Ok(dst)
        }
        CoreExpr::HostOpaqueLit { type_tag, handle } => {
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::HostOpaque);
            b.emit(SsaInst::HostOpaqueLit {
                dst,
                type_tag: type_tag.clone(),
                handle: *handle,
            });
            Ok(dst)
        }
        CoreExpr::BigIntLit { neg, words } => {
            if words.len() > 64 {
                return Err(LowerError::new(format!(
                    "BigIntLit words length {} exceeds limit 64 (< 2^4096)",
                    words.len()
                )));
            }
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::SmallInt);
            b.emit(SsaInst::BigIntLit {
                dst,
                neg: *neg,
                words: words.clone(),
            });
            Ok(dst)
        }
        CoreExpr::UnitLit | CoreExpr::Erased => {
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ConstInt { dst, val: 0 });
            Ok(dst)
        }
        CoreExpr::Force(inner) | CoreExpr::Assume { body: inner, .. } => {
            lower_val_expr(b, inner, env, reuse_token)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let mut rt = reuse_token;
            let val_tok = take_matching_reuse(&mut rt, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(name.clone(), v_reg);
            lower_val_expr(b, body, &next_env, rt)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            if occurs_in(name, value)
                && let Some(next_env) = try_lower_cyclic_thunk(b, name, value, env)?
            {
                return lower_val_expr(b, body, &next_env, reuse_token);
            }
            let mut rt = reuse_token;
            let val_tok = take_matching_reuse(&mut rt, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(name.clone(), v_reg);
            lower_val_expr(b, body, &next_env, rt)
        }
        CoreExpr::Prim { op, args } => {
            if *op == PrimOp::Neg && args.len() == 1 {
                let a = lower_val_expr(b, &args[0], env, None)?;
                let dst = b.fresh_vreg();
                b.emit(SsaInst::UnOp {
                    dst,
                    op: PrimOp::Neg,
                    arg: a,
                });
                return Ok(dst);
            }
            if args.len() != 2 {
                return Err(LowerError::new("binary prim expects 2 args"));
            }
            let lhs = lower_val_expr(b, &args[0], env, None)?;
            let rhs = lower_val_expr(b, &args[1], env, None)?;
            let dst = b.fresh_vreg();
            b.emit(SsaInst::BinOp {
                dst,
                op: *op,
                lhs,
                rhs,
            });
            Ok(dst)
        }
        CoreExpr::MakeCon { tag, fields, .. } => {
            let mut fregs = Vec::with_capacity(fields.len());
            for f in fields {
                fregs.push(lower_val_expr(b, f, env, None)?);
            }
            let dst = b.fresh_vreg();
            if let Some((tok, max_arity)) = reuse_token
                && fregs.len() <= max_arity
                && !fregs.is_empty()
            {
                b.stats.reuse_allocs += 1;
                b.emit(SsaInst::AllocReuse {
                    dst,
                    token: tok,
                    tag: *tag,
                    fields: fregs,
                });
                return Ok(dst);
            }
            b.emit(SsaInst::AllocCon {
                dst,
                tag: *tag,
                fields: fregs,
            });
            Ok(dst)
        }
        CoreExpr::App { func, args, .. } => {
            let mut rt = reuse_token;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut rt, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::Call {
                dst,
                func: func.clone(),
                args: arg_regs,
            });
            Ok(dst)
        }
        CoreExpr::BuiltinCall { name, args } => {
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::Builtin {
                dst,
                name: name.clone(),
                args: arg_regs,
            });
            Ok(dst)
        }
        CoreExpr::Closure { func, captures } => {
            let mut cap_regs = Vec::with_capacity(captures.len());
            for c in captures {
                cap_regs.push(lower_val_expr(b, c, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::MakeClosure {
                dst,
                func: func.clone(),
                captures: cap_regs,
            });
            Ok(dst)
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut rt = reuse_token;
            let c_reg = lower_val_expr(b, closure, env, None)?;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut rt, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ApplyClosure {
                dst,
                closure: c_reg,
                args: arg_regs,
            });
            Ok(dst)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_reg = lower_val_expr(b, cond, env, None)?;
            let res_reg = b.fresh_vreg();
            let then_bb = b.new_block(Vec::new());
            let else_bb = b.new_block(Vec::new());
            let join_bb = b.new_block(vec![res_reg]);

            b.set_term(SsaTerm::CondBr {
                cond: c_reg,
                then_target: then_bb,
                then_args: Vec::new(),
                else_target: else_bb,
                else_args: Vec::new(),
            });

            b.cur_bb = then_bb;
            let t_reg = lower_val_expr(b, then_br, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![t_reg],
            });

            b.cur_bb = else_bb;
            let e_reg = lower_val_expr(b, else_br, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![e_reg],
            });

            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s_reg = lower_val_expr(b, scrutinee, env, None)?;
            let tag_reg = b.fresh_vreg();
            b.emit(SsaInst::LoadTag {
                dst: tag_reg,
                src: s_reg,
            });
            let res_reg = b.fresh_vreg();
            let join_bb = b.new_block(vec![res_reg]);
            let mut cur_bb = b.cur_bb;

            for alt in alts {
                let alt_bb = b.new_block(Vec::new());
                let next_bb = b.new_block(Vec::new());
                let expected_tag = b.fresh_vreg();
                let cond_reg = b.fresh_vreg();
                b.cur_bb = cur_bb;
                b.emit(SsaInst::ConstInt {
                    dst: expected_tag,
                    val: alt.tag as i64,
                });
                b.emit(SsaInst::BinOp {
                    dst: cond_reg,
                    op: PrimOp::Eq,
                    lhs: tag_reg,
                    rhs: expected_tag,
                });
                b.set_term(SsaTerm::CondBr {
                    cond: cond_reg,
                    then_target: alt_bb,
                    then_args: Vec::new(),
                    else_target: next_bb,
                    else_args: Vec::new(),
                });

                b.cur_bb = alt_bb;
                let mut alt_env = env.clone();
                let ctor_fields = b.ctors.get(&alt.ctor_name).map(|c| &c.field_types);
                for (idx, binding) in alt.bindings.iter().enumerate() {
                    let f_reg = b.fresh_vreg();
                    let field_ty = ctor_fields
                        .and_then(|ft| ft.get(idx))
                        .copied()
                        .unwrap_or(ValType::Unknown);
                    b.set_seed_type(f_reg, field_ty);
                    b.emit(SsaInst::LoadField {
                        dst: f_reg,
                        src: s_reg,
                        index: idx,
                    });
                    alt_env.insert(binding.clone(), f_reg);
                }
                let scrut_reused = is_scrutinee_reused(s_reg, env, &alt.bindings, &alt.body);
                let reuse = if scrut_reused {
                    None
                } else {
                    maybe_emit_reuse(b, s_reg, alt.bindings.len(), &alt.body)
                };
                let val = lower_val_expr(b, &alt.body, &alt_env, reuse)?;
                b.set_term(SsaTerm::Br {
                    target: join_bb,
                    args: vec![val],
                });
                cur_bb = next_bb;
            }

            b.cur_bb = cur_bb;
            let def_val = if let Some(d) = default {
                lower_val_expr(b, d, env, reuse_token)?
            } else {
                let z = b.fresh_vreg();
                b.emit(SsaInst::ConstInt { dst: z, val: 0 });
                z
            };
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![def_val],
            });
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_regs = Vec::with_capacity(params.len());
            let mut j_env = env.clone();
            for p in params {
                let r = b.fresh_vreg();
                j_regs.push(r);
                j_env.insert(p.clone(), r);
            }
            let j_bb = b.new_block(j_regs);
            let res_reg = b.fresh_vreg();
            let after_bb = b.new_block(vec![res_reg]);
            b.joins.insert(name.clone(), j_bb);

            let saved = b.cur_bb;
            b.cur_bb = j_bb;
            let j_val = lower_val_expr(b, body, &j_env, None)?;
            b.set_term(SsaTerm::Br {
                target: after_bb,
                args: vec![j_val],
            });

            b.cur_bb = saved;
            let c_val = lower_val_expr(b, cont, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: after_bb,
                args: vec![c_val],
            });

            b.cur_bb = after_bb;
            Ok(res_reg)
        }
        CoreExpr::Jump { name, args } => {
            let Some(j_bb) = b.joins.get(name).copied() else {
                return Err(LowerError::new(format!("unknown join point '{name}'")));
            };
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            b.set_term(SsaTerm::Br {
                target: j_bb,
                args: arg_regs,
            });
            let dead_bb = b.new_block(Vec::new());
            b.cur_bb = dead_bb;
            Ok(b.fresh_vreg())
        }
        CoreExpr::Perform { eff, op, args } => {
            let decl = find_host_effect(b.host_effects, eff.as_deref(), op).ok_or_else(|| {
                LowerError::new(format!("unhandled algebraic effect operation '{op}'"))
            })?;
            if args.len() != decl.params.len() {
                return Err(LowerError::new(format!(
                    "host effect '{op}' expected {} argument(s), got {}",
                    decl.params.len(),
                    args.len()
                )));
            }
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, decl.ret);
            b.emit(SsaInst::HostCall {
                dst,
                eff: decl.eff.clone(),
                op: decl.op.clone(),
                import_module: decl.import_module.clone(),
                import_name: decl.import_name.clone(),
                args: arg_regs,
                arg_types: decl.params.clone(),
                ret_type: decl.ret,
                purity: decl.purity,
                metered: decl.metered,
            });
            Ok(dst)
        }
        CoreExpr::Handle { .. } | CoreExpr::Resume(_) => Err(LowerError::new(
            "unlowered algebraic effect handle/resume reached mSSA",
        )),
    }
}

fn if_convert_diamonds(func: &mut SsaFunc, stats: &mut OptimizationStats) {
    for bb_idx in 0..func.blocks.len() {
        let SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } = func.blocks[bb_idx].term.clone()
        else {
            continue;
        };
        if !then_args.is_empty() || !else_args.is_empty() || then_target == else_target {
            continue;
        }
        let then_bb = &func.blocks[then_target];
        let else_bb = &func.blocks[else_target];
        let (
            SsaTerm::Br {
                target: jt1,
                args: ja1,
            },
            SsaTerm::Br {
                target: jt2,
                args: ja2,
            },
        ) = (&then_bb.term, &else_bb.term)
        else {
            continue;
        };
        if jt1 != jt2 || ja1.len() != 1 || ja2.len() != 1 {
            continue;
        }
        if !is_pure_inline_block(&then_bb.insts) || !is_pure_inline_block(&else_bb.insts) {
            continue;
        }
        let then_insts = then_bb.insts.clone();
        let else_insts = else_bb.insts.clone();
        let then_val = ja1[0];
        let else_val = ja2[0];
        let join_target = *jt1;
        let dst = func.num_vregs;
        func.num_vregs += 1;
        func.vreg_types.push(ValType::Unknown);

        let cur = &mut func.blocks[bb_idx];
        cur.insts.extend(then_insts);
        cur.insts.extend(else_insts);
        cur.insts.push(SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        });
        cur.term = SsaTerm::Br {
            target: join_target,
            args: vec![dst],
        };
        stats.branches_eliminated += 1;
    }
}

fn is_pure_inline_block(insts: &[SsaInst]) -> bool {
    insts.len() <= 2
        && insts.iter().all(|i| {
            matches!(
                i,
                SsaInst::ConstInt { .. }
                    | SsaInst::ConstBool { .. }
                    | SsaInst::BinOp { .. }
                    | SsaInst::UnOp { .. }
                    | SsaInst::Select { .. }
                    | SsaInst::Copy { .. }
            )
        })
}

fn term_targets(term: &SsaTerm) -> Vec<BlockId> {
    match term {
        SsaTerm::Br { target, .. } => vec![*target],
        SsaTerm::CondBr {
            then_target,
            else_target,
            ..
        } => vec![*then_target, *else_target],
        _ => Vec::new(),
    }
}

fn compute_reachable_blocks(blocks: &[SsaBlock]) -> Vec<bool> {
    let mut reachable = vec![false; blocks.len()];
    if blocks.is_empty() {
        return reachable;
    }
    let mut stack = vec![0usize];
    reachable[0] = true;
    while let Some(bb_idx) = stack.pop() {
        for next in term_targets(&blocks[bb_idx].term) {
            if next < blocks.len() && !reachable[next] {
                reachable[next] = true;
                stack.push(next);
            }
        }
    }
    reachable
}

fn is_pure_hoistable_inst(inst: &SsaInst) -> bool {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::Select { .. }
        | SsaInst::Copy { .. } => true,
        SsaInst::UnOp { op, .. } => *op == PrimOp::Neg,
        SsaInst::BinOp { op, .. } => matches!(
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
        ),
        _ => false,
    }
}

fn inst_dst(inst: &SsaInst) -> Option<VReg> {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. }
        | SsaInst::HostOpaqueLit { dst, .. }
        | SsaInst::BigIntLit { dst, .. }
        | SsaInst::BinOp { dst, .. }
        | SsaInst::UnOp { dst, .. }
        | SsaInst::Select { dst, .. }
        | SsaInst::AllocCon { dst, .. }
        | SsaInst::DropReuse { dst_token: dst, .. }
        | SsaInst::AllocReuse { dst, .. }
        | SsaInst::LoadTag { dst, .. }
        | SsaInst::LoadField { dst, .. }
        | SsaInst::Call { dst, .. }
        | SsaInst::MakeClosure { dst, .. }
        | SsaInst::ClosureFlags { dst, .. }
        | SsaInst::ApplyClosure { dst, .. }
        | SsaInst::ApplyClosureStep { dst, .. }
        | SsaInst::Builtin { dst, .. }
        | SsaInst::HostCall { dst, .. }
        | SsaInst::Copy { dst, .. } => Some(*dst),
        SsaInst::Dup { .. }
        | SsaInst::Drop { .. }
        | SsaInst::StoreField { .. }
        | SsaInst::MakeImmortal { .. } => None,
    }
}

fn inst_inputs(inst: &SsaInst) -> Vec<VReg> {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstStr { .. }
        | SsaInst::HostOpaqueLit { .. }
        | SsaInst::BigIntLit { .. } => Vec::new(),
        SsaInst::UnOp { arg, .. }
        | SsaInst::DropReuse { src: arg, .. }
        | SsaInst::Dup { src: arg }
        | SsaInst::Drop { src: arg }
        | SsaInst::LoadTag { src: arg, .. }
        | SsaInst::LoadField { src: arg, .. }
        | SsaInst::ClosureFlags { closure: arg, .. }
        | SsaInst::Copy { src: arg, .. } => vec![*arg],
        SsaInst::BinOp { lhs, rhs, .. } => vec![*lhs, *rhs],
        SsaInst::StoreField { obj, val, .. } => vec![*obj, *val],
        SsaInst::MakeImmortal { obj } => vec![*obj],
        SsaInst::Select {
            cond,
            then_val,
            else_val,
            ..
        } => vec![*cond, *then_val, *else_val],
        SsaInst::AllocCon { fields, .. }
        | SsaInst::Call { args: fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::Builtin { args: fields, .. }
        | SsaInst::HostCall { args: fields, .. } => fields.clone(),
        SsaInst::AllocReuse { token, fields, .. } => {
            let mut u = vec![*token];
            u.extend_from_slice(fields);
            u
        }
        SsaInst::ApplyClosure { closure, args, .. }
        | SsaInst::ApplyClosureStep { closure, args, .. } => {
            let mut u = vec![*closure];
            u.extend_from_slice(args);
            u
        }
    }
}

fn rewrite_inst_uses(inst: &mut SsaInst, map: &BTreeMap<VReg, VReg>) {
    let sub = |r: &mut VReg| {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    };
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstStr { .. }
        | SsaInst::HostOpaqueLit { .. }
        | SsaInst::BigIntLit { .. } => {}
        SsaInst::UnOp { arg, .. }
        | SsaInst::DropReuse { src: arg, .. }
        | SsaInst::Dup { src: arg }
        | SsaInst::Drop { src: arg }
        | SsaInst::LoadTag { src: arg, .. }
        | SsaInst::LoadField { src: arg, .. }
        | SsaInst::ClosureFlags { closure: arg, .. }
        | SsaInst::Copy { src: arg, .. } => sub(arg),
        SsaInst::BinOp { lhs, rhs, .. } => {
            sub(lhs);
            sub(rhs);
        }
        SsaInst::StoreField { obj, val, .. } => {
            sub(obj);
            sub(val);
        }
        SsaInst::MakeImmortal { obj } => sub(obj),
        SsaInst::Select {
            cond,
            then_val,
            else_val,
            ..
        } => {
            sub(cond);
            sub(then_val);
            sub(else_val);
        }
        SsaInst::AllocCon { fields, .. }
        | SsaInst::Call { args: fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::Builtin { args: fields, .. }
        | SsaInst::HostCall { args: fields, .. } => fields.iter_mut().for_each(sub),
        SsaInst::AllocReuse { token, fields, .. } => {
            sub(token);
            fields.iter_mut().for_each(sub);
        }
        SsaInst::ApplyClosure { closure, args, .. }
        | SsaInst::ApplyClosureStep { closure, args, .. } => {
            sub(closure);
            args.iter_mut().for_each(sub);
        }
    }
}

fn rewrite_term_uses(term: &mut SsaTerm, map: &BTreeMap<VReg, VReg>) {
    let sub = |r: &mut VReg| {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    };
    match term {
        SsaTerm::Return { val } => sub(val),
        SsaTerm::TailCall { args, .. } | SsaTerm::Br { args, .. } => {
            args.iter_mut().for_each(sub);
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            sub(closure);
            args.iter_mut().for_each(sub);
        }
        SsaTerm::CondBr {
            cond,
            then_args,
            else_args,
            ..
        } => {
            sub(cond);
            then_args.iter_mut().for_each(sub);
            else_args.iter_mut().for_each(sub);
        }
        SsaTerm::Trap => {}
    }
}

pub fn licm_ssa(func: &mut SsaFunc, stats: &mut OptimizationStats) {
    if func.blocks.len() < 2 {
        return;
    }
    let SsaTerm::Br {
        target: 1,
        args: entry_args,
    } = func.blocks[0].term.clone()
    else {
        return;
    };
    let hdr_params = func.blocks[1].params.clone();
    if entry_args.len() != hdr_params.len() {
        return;
    }
    let reachable = compute_reachable_blocks(&func.blocks);
    let has_backedge = func
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1));
    if !has_backedge {
        return;
    }

    let mut param_is_inv = vec![true; hdr_params.len()];
    for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
        if !reachable[idx] {
            continue;
        }
        match &bb.term {
            SsaTerm::Br { target: 1, args } => {
                for (i, &p) in hdr_params.iter().enumerate() {
                    if args.get(i).copied() != Some(p) {
                        param_is_inv[i] = false;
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
                if *then_target == 1 {
                    for (i, &p) in hdr_params.iter().enumerate() {
                        if then_args.get(i).copied() != Some(p) {
                            param_is_inv[i] = false;
                        }
                    }
                }
                if *else_target == 1 {
                    for (i, &p) in hdr_params.iter().enumerate() {
                        if else_args.get(i).copied() != Some(p) {
                            param_is_inv[i] = false;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
        }
    }
    let mut subst: BTreeMap<VReg, VReg> = BTreeMap::new();
    for (i, &p) in hdr_params.iter().enumerate() {
        if param_is_inv[i] {
            subst.insert(p, entry_args[i]);
            inv_vregs.insert(entry_args[i]);
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for bb_idx in 1..func.blocks.len() {
            if !reachable[bb_idx] {
                continue;
            }
            let mut hoisted = Vec::new();
            let mut remaining = Vec::with_capacity(func.blocks[bb_idx].insts.len());
            for inst in std::mem::take(&mut func.blocks[bb_idx].insts) {
                let all_inv = is_pure_hoistable_inst(&inst)
                    && inst_inputs(&inst)
                        .iter()
                        .all(|r| inv_vregs.contains(subst.get(r).unwrap_or(r)));
                if all_inv {
                    let mut h = inst;
                    rewrite_inst_uses(&mut h, &subst);
                    if let Some(d) = inst_dst(&h) {
                        inv_vregs.insert(d);
                    }
                    hoisted.push(h);
                    stats.licm_hoisted += 1;
                    changed = true;
                } else {
                    remaining.push(inst);
                }
            }
            func.blocks[0].insts.extend(hoisted);
            func.blocks[bb_idx].insts = remaining;
        }
    }
    if !subst.is_empty() {
        for (idx, bb) in func.blocks.iter_mut().enumerate() {
            if !reachable[idx] {
                continue;
            }
            for inst in &mut bb.insts {
                rewrite_inst_uses(inst, &subst);
            }
            rewrite_term_uses(&mut bb.term, &subst);
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ExprKey {
    ConstInt(i64),
    ConstBool(bool),
    UnOp(u8, VReg),
    BinOp(u8, VReg, VReg),
    Select(VReg, VReg, VReg),
    Call(String, Vec<VReg>),
}

const fn prim_code(op: PrimOp) -> u8 {
    match op {
        PrimOp::Add => 1,
        PrimOp::Sub => 2,
        PrimOp::Mul => 3,
        PrimOp::Div => 4,
        PrimOp::Mod => 5,
        PrimOp::Neg => 6,
        PrimOp::Eq => 7,
        PrimOp::Ne => 8,
        PrimOp::Lt => 9,
        PrimOp::Le => 10,
        PrimOp::Gt => 11,
        PrimOp::Ge => 12,
        PrimOp::Append => 13,
        PrimOp::StrEq => 14,
    }
}

fn resolve_reg(replacements: &BTreeMap<VReg, VReg>, mut r: VReg) -> VReg {
    let mut steps = 0;
    while let Some(&next) = replacements.get(&r) {
        if next == r || steps > replacements.len() {
            break;
        }
        r = next;
        steps += 1;
    }
    r
}

pub fn cse_ssa(
    func: &mut SsaFunc,
    func_purities: &BTreeMap<String, Purity>,
    stats: &mut OptimizationStats,
) {
    let reachable = compute_reachable_blocks(&func.blocks);
    let mut global_map: BTreeMap<ExprKey, VReg> = BTreeMap::new();
    let mut global_consts: BTreeMap<VReg, i64> = BTreeMap::new();
    let mut replacements: BTreeMap<VReg, VReg> = BTreeMap::new();

    for bb_idx in 0..func.blocks.len() {
        if !reachable[bb_idx] {
            continue;
        }
        let mut local_map = if bb_idx == 0 {
            BTreeMap::new()
        } else {
            global_map.clone()
        };
        let mut local_consts = if bb_idx == 0 {
            BTreeMap::new()
        } else {
            global_consts.clone()
        };
        let mut new_insts = Vec::with_capacity(func.blocks[bb_idx].insts.len());

        for mut inst in std::mem::take(&mut func.blocks[bb_idx].insts) {
            rewrite_inst_uses(&mut inst, &replacements);
            match &inst {
                SsaInst::Copy { dst, src } => {
                    let root = resolve_reg(&replacements, *src);
                    replacements.insert(*dst, root);
                    stats.cse_eliminated += 1;
                    continue;
                }
                SsaInst::ConstInt { dst, val } => {
                    let key = ExprKey::ConstInt(*val);
                    if let Some(&existing) = local_map.get(&key) {
                        replacements.insert(*dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                    local_consts.insert(*dst, *val);
                }
                SsaInst::ConstBool { dst, val } => {
                    let key = ExprKey::ConstBool(*val);
                    if let Some(&existing) = local_map.get(&key) {
                        replacements.insert(*dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::BinOp { dst, op, lhs, rhs } if is_pure_hoistable_inst(&inst) => {
                    if let (Some(&cl), Some(&cr)) = (local_consts.get(lhs), local_consts.get(rhs)) {
                        if matches!(
                            op,
                            PrimOp::Eq
                                | PrimOp::Ne
                                | PrimOp::Lt
                                | PrimOp::Le
                                | PrimOp::Gt
                                | PrimOp::Ge
                        ) {
                            let bval = match op {
                                PrimOp::Eq => cl == cr,
                                PrimOp::Ne => cl != cr,
                                PrimOp::Lt => cl < cr,
                                PrimOp::Le => cl <= cr,
                                PrimOp::Gt => cl > cr,
                                PrimOp::Ge => cl >= cr,
                                _ => unreachable!(),
                            };
                            stats.cse_eliminated += 1;
                            let key = ExprKey::ConstBool(bval);
                            if let Some(&existing) = local_map.get(&key) {
                                replacements.insert(*dst, existing);
                                continue;
                            }
                            local_map.insert(key, *dst);
                            new_insts.push(SsaInst::ConstBool {
                                dst: *dst,
                                val: bval,
                            });
                            continue;
                        }
                        if matches!(op, PrimOp::Add | PrimOp::Sub | PrimOp::Mul) {
                            let fv = match op {
                                PrimOp::Add => cl.wrapping_add(cr),
                                PrimOp::Sub => cl.wrapping_sub(cr),
                                PrimOp::Mul => cl.wrapping_mul(cr),
                                _ => unreachable!(),
                            };
                            stats.cse_eliminated += 1;
                            let key = ExprKey::ConstInt(fv);
                            if let Some(&existing) = local_map.get(&key) {
                                replacements.insert(*dst, existing);
                                continue;
                            }
                            local_map.insert(key, *dst);
                            local_consts.insert(*dst, fv);
                            new_insts.push(SsaInst::ConstInt { dst: *dst, val: fv });
                            continue;
                        }
                    }
                    let (mut l, mut r) = (*lhs, *rhs);
                    if matches!(op, PrimOp::Add | PrimOp::Mul | PrimOp::Eq | PrimOp::Ne) && l > r {
                        std::mem::swap(&mut l, &mut r);
                    }
                    let key = ExprKey::BinOp(prim_code(*op), l, r);
                    if let Some(&existing) = local_map.get(&key) {
                        replacements.insert(*dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::UnOp { dst, op, arg } if *op == PrimOp::Neg => {
                    if let Some(&c) = local_consts.get(arg) {
                        let fv = c.wrapping_neg();
                        stats.cse_eliminated += 1;
                        let key = ExprKey::ConstInt(fv);
                        if let Some(&existing) = local_map.get(&key) {
                            replacements.insert(*dst, existing);
                            continue;
                        }
                        local_map.insert(key, *dst);
                        local_consts.insert(*dst, fv);
                        new_insts.push(SsaInst::ConstInt { dst: *dst, val: fv });
                        continue;
                    }
                    let key = ExprKey::UnOp(prim_code(*op), *arg);
                    if let Some(&existing) = local_map.get(&key) {
                        replacements.insert(*dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::Select {
                    dst,
                    cond,
                    then_val,
                    else_val,
                } => {
                    if then_val == else_val {
                        let root = resolve_reg(&replacements, *then_val);
                        replacements.insert(*dst, root);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    let key = ExprKey::Select(*cond, *then_val, *else_val);
                    if let Some(&existing) = local_map.get(&key) {
                        replacements.insert(*dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::Call {
                    dst,
                    func: callee,
                    args,
                } if func_purities.get(callee) == Some(&Purity::TotalPure) => {
                    let key = ExprKey::Call(callee.clone(), args.clone());
                    if let Some(&existing) = local_map.get(&key) {
                        replacements.insert(*dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                _ => {}
            }
            new_insts.push(inst);
        }
        func.blocks[bb_idx].insts = new_insts;
        rewrite_term_uses(&mut func.blocks[bb_idx].term, &replacements);
        if bb_idx == 0 {
            global_map = local_map;
            global_consts = local_consts;
        }
    }
    if !replacements.is_empty() {
        let resolved: BTreeMap<VReg, VReg> = replacements
            .keys()
            .map(|&k| (k, resolve_reg(&replacements, k)))
            .collect();
        for (idx, bb) in func.blocks.iter_mut().enumerate() {
            if !reachable[idx] {
                continue;
            }
            for inst in &mut bb.insts {
                rewrite_inst_uses(inst, &resolved);
            }
            rewrite_term_uses(&mut bb.term, &resolved);
        }
    }
}

pub fn lower_trampolines(
    program: &mut SsaProgram,
    target: TargetTriple,
    tail_mode: TailCallMode,
    stats: &mut OptimizationStats,
) {
    let mut participants: BTreeSet<String> = BTreeSet::new();
    let func_names: BTreeSet<String> = program.funcs.iter().map(|f| f.name.clone()).collect();

    for f in &program.funcs {
        let mut is_seed =
            f.name == "__tramp_id" || f.name.ends_with("__cps") || f.name.starts_with("__tramp_k_");
        if !is_seed {
            for bb in &f.blocks {
                match &bb.term {
                    SsaTerm::TailApplyClosure { .. } => {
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
        if is_seed {
            participants.insert(f.name.clone());
        }
    }

    if participants.is_empty() {
        return;
    }

    // Forward propagate through TailCall targets, plus any TailCall SCC containing a participant.
    loop {
        let mut added = false;
        for f in &program.funcs {
            if !participants.contains(&f.name) {
                continue;
            }
            for bb in &f.blocks {
                if let SsaTerm::TailCall { func: callee, .. } = &bb.term
                    && func_names.contains(callee)
                    && participants.insert(callee.clone())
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

    let arities: BTreeMap<String, usize> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), f.params.len()))
        .collect();

    let mut needed_call_thunks: BTreeSet<String> = BTreeSet::new();
    let mut needed_apply_arities: BTreeSet<usize> = BTreeSet::new();
    let mut step_funcs: Vec<SsaFunc> = Vec::new();

    for f in &mut program.funcs {
        if !participants.contains(&f.name) {
            // Non-participant tail-calling a participant calls the driver wrapper cleanly.
            let mut extra_vregs = f.num_vregs;
            for bb in &mut f.blocks {
                if let SsaTerm::TailCall { func: callee, args } = &bb.term
                    && participants.contains(callee)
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

        let step_name = format!("{}__tramp_step", f.name);
        let mut step = f.clone();
        step.name = step_name.clone();
        step.is_pub = false;
        step.returns_bounce = true;
        step.step_func = None;
        step.ret_type = ValType::HeapPtr;
        step.purity = if f.purity > Purity::PartialPure {
            f.purity
        } else {
            Purity::PartialPure
        };

        for bb in &mut step.blocks {
            match std::mem::replace(&mut bb.term, SsaTerm::Trap) {
                SsaTerm::Return { val } => {
                    let dst = step.num_vregs;
                    step.num_vregs += 1;
                    bb.insts.push(SsaInst::AllocCon {
                        dst,
                        tag: TAG_TRAMP_DONE,
                        fields: vec![val],
                    });
                    bb.term = SsaTerm::Return { val: dst };
                }
                SsaTerm::TailCall { func: callee, args } => {
                    if participants.contains(&callee) {
                        needed_call_thunks.insert(callee.clone());
                        let pack = step.num_vregs;
                        let thunk = step.num_vregs + 1;
                        let more = step.num_vregs + 2;
                        step.num_vregs += 3;
                        bb.insts.push(SsaInst::AllocCon {
                            dst: pack,
                            tag: TAG_TRAMP_PACK,
                            fields: args,
                        });
                        bb.insts.push(SsaInst::MakeClosure {
                            dst: thunk,
                            func: format!("{callee}__tramp_thunk"),
                            captures: vec![pack],
                        });
                        bb.insts.push(SsaInst::AllocCon {
                            dst: more,
                            tag: TAG_TRAMP_MORE,
                            fields: vec![thunk],
                        });
                        bb.term = SsaTerm::Return { val: more };
                    } else {
                        let res = step.num_vregs;
                        let done = step.num_vregs + 1;
                        step.num_vregs += 2;
                        bb.insts.push(SsaInst::Call {
                            dst: res,
                            func: callee,
                            args,
                        });
                        bb.insts.push(SsaInst::AllocCon {
                            dst: done,
                            tag: TAG_TRAMP_DONE,
                            fields: vec![res],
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
                        });
                        bb.term = SsaTerm::Return { val: done };
                    } else {
                        let arity = args.len();
                        needed_apply_arities.insert(arity);
                        let mut fields = Vec::with_capacity(1 + arity);
                        fields.push(closure);
                        fields.extend(args);
                        let pack = step.num_vregs;
                        let thunk = step.num_vregs + 1;
                        let more = step.num_vregs + 2;
                        step.num_vregs += 3;
                        bb.insts.push(SsaInst::AllocCon {
                            dst: pack,
                            tag: TAG_TRAMP_PACK,
                            fields,
                        });
                        bb.insts.push(SsaInst::MakeClosure {
                            dst: thunk,
                            func: format!("__tramp_apply_step_{arity}"),
                            captures: vec![pack],
                        });
                        bb.insts.push(SsaInst::AllocCon {
                            dst: more,
                            tag: TAG_TRAMP_MORE,
                            fields: vec![thunk],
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
        let thunk_v = next_vreg + 5;
        let zero_v = next_vreg + 6;
        let next_b = next_vreg + 7;
        let res_v = next_vreg + 8;
        next_vreg += 9;

        let bb0 = SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![SsaInst::Call {
                dst: init_b,
                func: step_name.clone(),
                args: orig_params,
            }],
            term: SsaTerm::Br {
                target: 1,
                args: vec![init_b],
            },
        };
        let bb1 = SsaBlock {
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
        let bb2 = SsaBlock {
            id: 2,
            params: Vec::new(),
            insts: vec![
                SsaInst::LoadField {
                    dst: thunk_v,
                    src: loop_b,
                    index: 0,
                },
                SsaInst::ConstInt {
                    dst: zero_v,
                    val: 0,
                },
                SsaInst::ApplyClosure {
                    dst: next_b,
                    closure: thunk_v,
                    args: vec![zero_v],
                },
                SsaInst::Drop { src: thunk_v },
                SsaInst::Drop { src: loop_b },
            ],
            term: SsaTerm::Br {
                target: 1,
                args: vec![next_b],
            },
        };
        let bb3 = SsaBlock {
            id: 3,
            params: Vec::new(),
            insts: vec![
                SsaInst::LoadField {
                    dst: res_v,
                    src: loop_b,
                    index: 0,
                },
                SsaInst::Drop { src: loop_b },
            ],
            term: SsaTerm::Return { val: res_v },
        };

        f.borrowed_params = BTreeSet::new();
        f.returns_bounce = false;
        f.step_func = Some(step_name);
        f.blocks = vec![bb0, bb1, bb2, bb3];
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
        stats.rc_drops_emitted += 3;
        stats.trampolines_lowered += 1;
    }

    program.funcs.extend(step_funcs);

    for callee in needed_call_thunks {
        let arity = arities[&callee];
        let mut insts = Vec::with_capacity(arity + 2);
        let mut loaded_args = Vec::with_capacity(arity);
        let mut next_vreg = 2usize;
        for idx in 0..arity {
            let v = next_vreg;
            next_vreg += 1;
            insts.push(SsaInst::LoadField {
                dst: v,
                src: 0, // pack
                index: idx,
            });
            loaded_args.push(v);
        }
        insts.push(SsaInst::Drop { src: 0 });
        let res = next_vreg;
        next_vreg += 1;
        insts.push(SsaInst::Call {
            dst: res,
            func: format!("{callee}__tramp_step"),
            args: loaded_args,
        });
        stats.rc_drops_emitted += 1;
        program.funcs.push(SsaFunc {
            name: format!("{callee}__tramp_thunk"),
            is_pub: false,
            params: vec![0, 1],
            borrowed_params: BTreeSet::new(),
            returns_bounce: true,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts,
                term: SsaTerm::Return { val: res },
            }],
            num_vregs: next_vreg,
            vreg_types: {
                let mut vt = vec![ValType::Unknown; next_vreg];
                if !vt.is_empty() {
                    vt[0] = ValType::HeapPtr;
                }
                vt
            },
            ret_type: ValType::HeapPtr,
            purity: Purity::PartialPure,
        });
    }

    for arity in needed_apply_arities {
        let mut next_vreg = 2usize;
        let clo = next_vreg;
        next_vreg += 1;
        let mut insts_bb0 = vec![SsaInst::LoadField {
            dst: clo,
            src: 0, // pack
            index: 0,
        }];
        let mut loaded_args = Vec::with_capacity(arity);
        for idx in 0..arity {
            let v = next_vreg;
            next_vreg += 1;
            insts_bb0.push(SsaInst::LoadField {
                dst: v,
                src: 0,
                index: idx + 1,
            });
            loaded_args.push(v);
        }
        insts_bb0.push(SsaInst::Drop { src: 0 });
        stats.rc_drops_emitted += 1;
        let flags_v = next_vreg;
        let neg1_v = next_vreg + 1;
        let is_step_v = next_vreg + 2;
        next_vreg += 3;
        insts_bb0.push(SsaInst::ClosureFlags {
            dst: flags_v,
            closure: clo,
        });
        insts_bb0.push(SsaInst::ConstInt {
            dst: neg1_v,
            val: -1,
        });
        insts_bb0.push(SsaInst::BinOp {
            dst: is_step_v,
            op: PrimOp::Gt,
            lhs: flags_v,
            rhs: neg1_v,
        });

        let step_res = next_vreg;
        next_vreg += 1;
        let bb1 = SsaBlock {
            id: 1,
            params: Vec::new(),
            insts: vec![SsaInst::ApplyClosureStep {
                dst: step_res,
                closure: clo,
                args: loaded_args.clone(),
            }],
            term: SsaTerm::Return { val: step_res },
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
                    closure: clo,
                    args: loaded_args,
                },
                SsaInst::AllocCon {
                    dst: done_res,
                    tag: TAG_TRAMP_DONE,
                    fields: vec![val_res],
                },
            ],
            term: SsaTerm::Return { val: done_res },
        };

        let bb0 = SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: insts_bb0,
            term: SsaTerm::CondBr {
                cond: is_step_v,
                then_target: 1,
                then_args: Vec::new(),
                else_target: 2,
                else_args: Vec::new(),
            },
        };

        program.funcs.push(SsaFunc {
            name: format!("__tramp_apply_step_{arity}"),
            is_pub: false,
            params: vec![0, 1],
            borrowed_params: BTreeSet::new(),
            returns_bounce: true,
            step_func: None,
            blocks: vec![bb0, bb1, bb2],
            num_vregs: next_vreg,
            vreg_types: {
                let mut vt = vec![ValType::Unknown; next_vreg];
                if !vt.is_empty() {
                    vt[0] = ValType::HeapPtr;
                }
                vt
            },
            ret_type: ValType::HeapPtr,
            purity: Purity::PartialPure,
        });
    }

    infer_vreg_types(program, stats);
}

pub fn infer_vreg_types(program: &mut SsaProgram, stats: &mut OptimizationStats) {
    let func_ret_types: BTreeMap<String, ValType> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), f.ret_type))
        .collect();

    for func in &mut program.funcs {
        infer_func_vreg_types(func, &func_ret_types);
    }

    stats.scalar_vregs = 0;
    stats.heap_ptr_vregs = 0;
    stats.small_int_vregs = 0;
    stats.unknown_vregs = 0;
    stats.rc_scalar_skipped = 0;
    for func in &program.funcs {
        for ty in &func.vreg_types {
            match ty {
                ValType::Scalar => stats.scalar_vregs += 1,
                ValType::HeapPtr | ValType::HostOpaque => stats.heap_ptr_vregs += 1,
                ValType::SmallInt => stats.small_int_vregs += 1,
                ValType::Unknown => stats.unknown_vregs += 1,
            }
        }
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::Dup { src } | SsaInst::Drop { src } = inst
                    && func.vreg_types.get(*src) == Some(&ValType::Scalar)
                {
                    stats.rc_scalar_skipped += 1;
                }
            }
        }
    }
}

fn join_val_type(cur: Option<ValType>, incoming: Option<ValType>) -> Option<ValType> {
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

fn update_vreg_type(types: &mut [Option<ValType>], reg: VReg, incoming: Option<ValType>) -> bool {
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

fn infer_func_vreg_types(func: &mut SsaFunc, func_ret_types: &BTreeMap<String, ValType>) {
    let n = func.num_vregs;
    let mut types: Vec<Option<ValType>> = vec![None; n];

    for &r in &func.params {
        if r < n {
            let pty = func.vreg_types.get(r).copied().unwrap_or(ValType::Unknown);
            update_vreg_type(&mut types, r, Some(pty));
        }
    }

    loop {
        let mut changed = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::ConstInt { dst, .. }
                    | SsaInst::ConstBool { dst, .. }
                    | SsaInst::LoadTag { dst, .. }
                    | SsaInst::ClosureFlags { dst, .. }
                    | SsaInst::DropReuse { dst_token: dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::UnOp { dst, arg, .. } => {
                        let a_ty = types.get(*arg).copied().flatten();
                        let ty = if a_ty == Some(ValType::SmallInt)
                            || func.ret_type == ValType::SmallInt
                        {
                            ValType::SmallInt
                        } else {
                            ValType::Scalar
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BinOp { dst, op, lhs, rhs } => {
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
                                | PrimOp::StrEq
                        );
                        let is_small =
                            l_ty == Some(ValType::SmallInt) || r_ty == Some(ValType::SmallInt);
                        let ty = if *op == PrimOp::Append {
                            ValType::HeapPtr
                        } else if !is_cmp && is_small {
                            ValType::SmallInt
                        } else {
                            ValType::Scalar
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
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
                    | SsaInst::MakeClosure { dst, .. }
                    | SsaInst::ConstStr { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                    }
                    SsaInst::Builtin { dst, name, .. } => {
                        let ty = match name.as_str() {
                            "List.range" | "List.reverse" => ValType::HeapPtr,
                            "List.length" | "List.isEmpty" | "String.length" => ValType::Scalar,
                            _ => ValType::Unknown,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::Call {
                        dst, func: callee, ..
                    } => {
                        let ty = func_ret_types
                            .get(callee)
                            .copied()
                            .unwrap_or(ValType::Unknown);
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::LoadField { dst, .. } => {
                        let ty = func
                            .vreg_types
                            .get(*dst)
                            .copied()
                            .unwrap_or(ValType::Unknown);
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::ApplyClosure { dst, .. } | SsaInst::ApplyClosureStep { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Unknown));
                    }
                    SsaInst::Copy { dst, src } => {
                        let incoming = types.get(*src).copied().flatten();
                        changed |= update_vreg_type(&mut types, *dst, incoming);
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
                    }
                    SsaInst::Dup { .. }
                    | SsaInst::Drop { .. }
                    | SsaInst::StoreField { .. }
                    | SsaInst::MakeImmortal { .. } => {}
                }
            }
            match &bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(target_bb) = func.blocks.get(*target) {
                        for (&p, &a) in target_bb.params.iter().zip(args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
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
                        }
                    }
                    if let Some(target_bb) = func.blocks.get(*else_target) {
                        for (&p, &a) in target_bb.params.iter().zip(else_args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                        }
                    }
                }
                SsaTerm::TailCall { .. }
                | SsaTerm::TailApplyClosure { .. }
                | SsaTerm::Return { .. }
                | SsaTerm::Trap => {}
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
}

fn find_host_effect<'a>(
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

fn is_unoptimizable_tail_call(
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
    }
}
