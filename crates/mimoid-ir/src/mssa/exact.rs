//! Replaces exact-integer operations by a fast path on immediates and calls of the library
//! (root ADR 0185).

use super::*;
use crate::exact::{ExactFn, exact_builtin, exact_library};

/// Replaces every exact operation of `program` and adds the library functions it then calls.
/// With `checked`, the program goes on after a failure (see [`exact_library`]).
pub(super) fn expand_exact_ops(
    program: &mut SsaProgram,
    checked: bool,
    stats: &mut OptimizationStats,
) -> Result<(), LowerError> {
    let mut used = BTreeSet::new();
    for func in &mut program.funcs {
        expand_func(func, &mut used)?;
    }
    if !used.is_empty() {
        program.funcs.extend(lower_library(&used, checked, stats)?);
    }
    Ok(())
}

/// Lowers the library functions, which are optimized even when the program is not.
fn lower_library(
    used: &BTreeSet<ExactFn>,
    checked: bool,
    stats: &mut OptimizationStats,
) -> Result<Vec<SsaFunc>, LowerError> {
    let mut core = CoreProgram::new();
    core.funcs = exact_library(used, checked, &mut core.syms);
    let mut env = SsaFuncEnv::with_capacity(core.funcs.len());
    let mut names = SymTable::with_capacity(core.funcs.len());
    for f in &core.funcs {
        env.register(f, true);
        names.intern(&f.name);
    }
    let exceptions = analyze_exceptions(&core);
    let mut thunks = Vec::new();
    let mut thunk_counter = 0;
    let mut funcs = Vec::with_capacity(core.funcs.len());
    for f in &core.funcs {
        let (mut ssa, mut ctor_fields) = lower_func(
            f,
            &core.syms,
            &[],
            &[],
            &BTreeMap::new(),
            &[],
            &env,
            &exceptions,
            true,
            false,
            &mut thunks,
            &mut thunk_counter,
            &mut names,
            stats,
        )?;
        optimize_ssa_func(&mut ssa, &env, &mut ctor_fields, stats, None, true, None);
        funcs.push(ssa);
    }
    let mut library = SsaProgram {
        funcs,
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
        origins: Vec::new(),
        thunk_origins: BTreeMap::new(),
        cafs: Vec::new(),
        closure_cycles: Default::default(),
    };
    compact_cfg(&mut library);
    infer_vreg_types(&mut library, stats);
    Ok(library.funcs)
}

/// An exact operation, with its position in its block.
struct Site {
    index: usize,
    dst: VReg,
    op: Op,
}

#[derive(Clone, Copy)]
enum Op {
    Arith(PrimOp, VReg, VReg),
    Compare(PrimOp, VReg, VReg),
    Neg(VReg),
}

fn expand_func(func: &mut SsaFunc, used: &mut BTreeSet<ExactFn>) -> Result<(), LowerError> {
    call_builtins(func, used);
    let sites = find_sites(func);
    check_int_kinds(func, &sites)?;
    if sites.iter().all(Vec::is_empty) {
        return Ok(());
    }
    let small = small_constants(func);
    let sites = drop_added_zeros(func, sites, &small);
    let use_counts = {
        let mut counts = vec![0usize; func.num_vregs];
        for bb in &func.blocks {
            for inst in &bb.insts {
                for_each_inst_input(inst, |r| counts[r] += 1);
            }
            for r in term_inputs(&bb.term) {
                counts[r] += 1;
            }
        }
        counts
    };

    let blocks = std::mem::take(&mut func.blocks);
    let mut out = Expander {
        blocks: Vec::with_capacity(blocks.len()),
        num_vregs: func.num_vregs,
        vreg_types: std::mem::take(&mut func.vreg_types),
        small,
        used,
    };
    let mut starts = Vec::with_capacity(blocks.len());
    for (block, sites) in blocks.into_iter().zip(sites) {
        starts.push(out.blocks.len());
        out.block(block, &sites, &use_counts);
    }
    func.blocks = out.blocks.into_iter().map(|b| b.finish(&starts)).collect();
    func.num_vregs = out.num_vregs;
    func.vreg_types = out.vreg_types;
    Ok(())
}

/// Compares the kind that the frontend gave each integer operation with the choice made here:
/// `sites` are the exact operations, and every other one is on 64-bit integers (root ADR 0471).
fn check_int_kinds(func: &SsaFunc, sites: &[Vec<Site>]) -> Result<(), LowerError> {
    for (bb, sites) in func.blocks.iter().zip(sites) {
        let mut exact = sites.iter().map(|s| s.index).peekable();
        for (index, inst) in bb.insts.iter().enumerate() {
            let is_exact = exact.next_if_eq(&index).is_some();
            let (SsaInst::BinOp { op, kind, .. } | SsaInst::UnOp { op, kind, .. }) = inst else {
                continue;
            };
            let chosen = if is_exact {
                IntKind::Exact
            } else {
                IntKind::Wrap64
            };
            if kind.join(chosen).is_none() {
                return Err(LowerError::new(format!(
                    "internal error: in '{}', {op:?} is marked {kind:?}, but the compiler chose \
                     {chosen:?} (root ADR 0471)",
                    func.name
                )));
            }
        }
    }
    Ok(())
}

/// Replaces the exact builtins by calls of the library.
fn call_builtins(func: &mut SsaFunc, used: &mut BTreeSet<ExactFn>) {
    for bb in &mut func.blocks {
        for inst in &mut bb.insts {
            let SsaInst::Builtin { dst, name, args } = inst else {
                continue;
            };
            let Some(f) = exact_builtin(name, args.len()) else {
                continue;
            };
            used.insert(f);
            *inst = SsaInst::Call {
                dst: *dst,
                func: f.function(),
                args: std::mem::take(args),
            };
        }
    }
}

fn find_sites(func: &SsaFunc) -> Vec<Vec<Site>> {
    let ty = |r: VReg| func.vreg_types.get(r).copied().unwrap_or(ValType::Unknown);
    let site = |inst: &SsaInst| match *inst {
        SsaInst::BinOp {
            dst, op, lhs, rhs, ..
        } if is_smallint_binop_types(op, ty(lhs), ty(rhs), ty(dst)) => {
            let op = if is_int_cmp_prim(op) {
                Op::Compare(op, lhs, rhs)
            } else {
                Op::Arith(op, lhs, rhs)
            };
            Some((dst, op))
        }
        SsaInst::UnOp {
            dst,
            op: PrimOp::Neg,
            arg,
            ..
        } if ty(arg) == ValType::SmallInt || ty(dst) == ValType::SmallInt => {
            Some((dst, Op::Neg(arg)))
        }
        _ => None,
    };
    func.blocks
        .iter()
        .map(|bb| {
            bb.insts
                .iter()
                .enumerate()
                .filter_map(|(index, inst)| site(inst).map(|(dst, op)| Site { index, dst, op }))
                .collect()
        })
        .collect()
}

/// The registers that hold a known immediate, with its value.
fn small_constants(func: &SsaFunc) -> BTreeMap<VReg, i64> {
    let ints = const_int_regs(func);
    func.blocks
        .iter()
        .flat_map(|bb| &bb.insts)
        .filter_map(|inst| match inst {
            SsaInst::BigIntLit { dst, neg, words } => {
                let (low, high) = words.split_first()?;
                let limit = (1u64 << 62) - u64::from(!neg);
                (high.iter().all(|&w| w == 0) && *low <= limit).then(|| {
                    let n = *low as i64;
                    (*dst, if *neg { -n } else { n })
                })
            }
            SsaInst::UnOp {
                dst,
                op: PrimOp::ExactFromSmall,
                arg,
                ..
            } => ints[*arg].map(|n| (*dst, n)),
            _ => None,
        })
        .collect()
}

/// Removes each `x + 0`, by which a frontend marks `x` as exact, and lets `x` stand for it.
fn drop_added_zeros(
    func: &mut SsaFunc,
    mut sites: Vec<Vec<Site>>,
    small: &BTreeMap<VReg, i64>,
) -> Vec<Vec<Site>> {
    let mut alias: BTreeMap<VReg, VReg> = BTreeMap::new();
    for site in sites.iter().flatten() {
        if let Op::Arith(PrimOp::Add, x, y) = site.op {
            let is_uniform = !func.vreg_types.get(x).copied().is_some_and(is_raw_val_type);
            if small.get(&y) == Some(&0) && is_uniform {
                alias.insert(site.dst, x);
            }
        }
    }
    if alias.is_empty() {
        return sites;
    }
    // An alias may stand for another one: follow it to the value itself.
    let resolved: BTreeMap<VReg, VReg> = alias
        .keys()
        .map(|&dst| {
            let mut x = dst;
            while let Some(&next) = alias.get(&x) {
                x = next;
            }
            (dst, x)
        })
        .collect();
    let of = |r: VReg| resolved.get(&r).copied().unwrap_or(r);
    for (bb, sites) in func.blocks.iter_mut().zip(&mut sites) {
        for inst in &mut bb.insts {
            rewrite_inst_uses(inst, &resolved);
        }
        rewrite_term_uses(&mut bb.term, &resolved);
        sites.retain(|s| !resolved.contains_key(&s.dst));
        let mut index = 0;
        let mut removed = Vec::new();
        bb.insts.retain(|inst| {
            let keep = inst_dst(inst).is_none_or(|d| !resolved.contains_key(&d));
            if !keep {
                removed.push(index);
            }
            index += 1;
            keep
        });
        for s in sites {
            s.index -= removed.iter().filter(|&&r| r < s.index).count();
            s.op = match s.op {
                Op::Arith(op, x, y) => Op::Arith(op, of(x), of(y)),
                Op::Compare(op, x, y) => Op::Compare(op, of(x), of(y)),
                Op::Neg(x) => Op::Neg(of(x)),
            };
        }
    }
    sites
}

/// A block of the new function. Its terminator names the blocks of the old function or, with
/// `new_targets`, of the new one.
struct NewBlock {
    block: SsaBlock,
    new_targets: bool,
}

impl NewBlock {
    fn finish(mut self, starts: &[BlockId]) -> SsaBlock {
        if !self.new_targets {
            match &mut self.block.term {
                SsaTerm::Br { target, .. } => *target = starts[*target],
                SsaTerm::CondBr {
                    then_target,
                    else_target,
                    ..
                } => {
                    *then_target = starts[*then_target];
                    *else_target = starts[*else_target];
                }
                _ => {}
            }
        }
        self.block
    }
}

struct Expander<'a> {
    blocks: Vec<NewBlock>,
    num_vregs: usize,
    vreg_types: Vec<ValType>,
    small: BTreeMap<VReg, i64>,
    used: &'a mut BTreeSet<ExactFn>,
}

/// An operand: a register, and the 64-bit integer when it is a known immediate.
#[derive(Clone, Copy)]
struct Operand {
    reg: VReg,
    known: Option<i64>,
}

impl Expander<'_> {
    fn fresh(&mut self, ty: ValType) -> VReg {
        let r = self.num_vregs;
        self.num_vregs += 1;
        self.vreg_types.resize(self.num_vregs, ValType::Unknown);
        self.vreg_types[r] = ty;
        r
    }

    fn scalar(&mut self, insts: &mut Vec<SsaInst>, inst: impl FnOnce(VReg) -> SsaInst) -> VReg {
        let dst = self.fresh(ValType::Scalar);
        insts.push(inst(dst));
        dst
    }

    fn int(&mut self, insts: &mut Vec<SsaInst>, val: i64) -> VReg {
        self.scalar(insts, |dst| SsaInst::ConstInt { dst, val })
    }

    fn unary(&mut self, insts: &mut Vec<SsaInst>, op: PrimOp, arg: VReg) -> VReg {
        self.scalar(insts, |dst| SsaInst::UnOp {
            dst,
            op,
            kind: IntKind::Unresolved,
            arg,
        })
    }

    fn binary(&mut self, insts: &mut Vec<SsaInst>, op: PrimOp, lhs: VReg, rhs: VReg) -> VReg {
        self.scalar(insts, |dst| SsaInst::BinOp {
            dst,
            op,
            kind: IntKind::Unresolved,
            lhs,
            rhs,
        })
    }

    /// Whether the 64-bit integer `n` fits in 63 bits.
    fn fits(&mut self, insts: &mut Vec<SsaInst>, n: VReg) -> VReg {
        let one = self.int(insts, 1);
        let up = self.binary(insts, PrimOp::Shl, n, one);
        let down = self.binary(insts, PrimOp::AShr, up, one);
        self.binary(insts, PrimOp::Eq, down, n)
    }

    /// Whether the 64-bit integer `n` is in `-2^31 .. 2^31`.
    fn fits_32(&mut self, insts: &mut Vec<SsaInst>, n: VReg) -> VReg {
        let half = self.int(insts, 1 << 31);
        let moved = self.binary(insts, PrimOp::Add, n, half);
        let range = self.int(insts, 1 << 32);
        self.binary(insts, PrimOp::ULt, moved, range)
    }

    fn operand(&self, r: VReg) -> Operand {
        Operand {
            reg: r,
            known: self.small.get(&r).copied(),
        }
    }

    /// Whether every operand is an immediate, or `None` when that is known.
    fn all_small(&mut self, insts: &mut Vec<SsaInst>, operands: &[Operand]) -> Option<VReg> {
        operands
            .iter()
            .filter(|o| o.known.is_none())
            .fold(None, |all, o| {
                let is_small = self.unary(insts, PrimOp::ExactIsSmall, o.reg);
                Some(match all {
                    Some(all) => self.binary(insts, PrimOp::BitAnd, all, is_small),
                    None => is_small,
                })
            })
    }

    fn value(&mut self, insts: &mut Vec<SsaInst>, o: Operand) -> VReg {
        match o.known {
            Some(n) => self.int(insts, n),
            None => self.unary(insts, PrimOp::ExactSmallVal, o.reg),
        }
    }

    fn push(&mut self, params: Vec<VReg>, insts: Vec<SsaInst>, term: SsaTerm, new_targets: bool) {
        self.blocks.push(NewBlock {
            block: SsaBlock {
                id: self.blocks.len(),
                params,
                insts,
                term,
            },
            new_targets,
        });
    }

    fn block(&mut self, block: SsaBlock, sites: &[Site], use_counts: &[usize]) {
        let SsaBlock {
            mut params,
            insts,
            term,
            ..
        } = block;
        let total = insts.len();
        let mut insts = insts.into_iter();
        let mut done = 0;
        let mut head: Vec<SsaInst> = Vec::new();
        for site in sites {
            head.extend(insts.by_ref().take(site.index - done));
            insts.next();
            done = site.index + 1;
            let branch = match (&term, site.op) {
                (SsaTerm::CondBr { cond, .. }, Op::Compare(..))
                    if *cond == site.dst && use_counts[site.dst] == 1 && done == total =>
                {
                    Some(&term)
                }
                _ => None,
            };
            self.site(params, head, site, branch);
            if branch.is_some() {
                return;
            }
            // The rest of the block starts with the result.
            params = vec![site.dst];
            head = Vec::new();
        }
        head.extend(insts);
        self.push(params, head, term, false);
    }

    /// Ends the block `params`, `head` with the operation of `site`. The result goes to the
    /// block after the ones added here, or decides `branch` when that is given.
    fn site(
        &mut self,
        params: Vec<VReg>,
        mut head: Vec<SsaInst>,
        site: &Site,
        branch: Option<&SsaTerm>,
    ) {
        let operands: Vec<Operand> = match site.op {
            Op::Arith(_, x, y) | Op::Compare(_, x, y) => vec![x, y],
            Op::Neg(x) => vec![x],
        }
        .into_iter()
        .map(|r| self.operand(r))
        .collect();
        let regs: Vec<VReg> = operands.iter().map(|o| o.reg).collect();
        let is_small = self.all_small(&mut head, &operands);

        let first = self.blocks.len();
        let is_compare = matches!(site.op, Op::Compare(..));
        // The blocks: this one, the fast path, the immediate result unless the fast path always
        // has one, the call, and the rest of the block.
        let slow = first + if is_compare { 2 } else { 3 };
        let after = slow + 1;
        let to_fast = match is_small {
            Some(cond) => SsaTerm::CondBr {
                cond,
                then_target: first + 1,
                then_args: Vec::new(),
                else_target: slow,
                else_args: Vec::new(),
            },
            None => SsaTerm::Br {
                target: first + 1,
                args: Vec::new(),
            },
        };
        self.push(params, head, to_fast, true);

        let mut fast = Vec::new();
        let values: Vec<VReg> = operands.iter().map(|&o| self.value(&mut fast, o)).collect();
        let mut call = Vec::new();
        match site.op {
            Op::Compare(op, ..) => {
                let result = self.binary(&mut fast, op, values[0], values[1]);
                let order = self.call(&mut call, ExactFn::Cmp, regs);
                let zero = self.int(&mut call, 0);
                let slow_result = self.binary(&mut call, op, order, zero);
                for (insts, result) in [(fast, result), (call, slow_result)] {
                    let (term, new_targets) = match branch {
                        Some(term) => {
                            let mut term = term.clone();
                            if let SsaTerm::CondBr { cond, .. } = &mut term {
                                *cond = result;
                            }
                            (term, false)
                        }
                        None => (
                            SsaTerm::Br {
                                target: after,
                                args: vec![result],
                            },
                            true,
                        ),
                    };
                    self.push(Vec::new(), insts, term, new_targets);
                }
            }
            Op::Arith(..) | Op::Neg(_) => {
                let (f, result, fits) = self.compute(&mut fast, site.op, &values);
                self.push(
                    Vec::new(),
                    fast,
                    SsaTerm::CondBr {
                        cond: fits,
                        then_target: first + 2,
                        then_args: Vec::new(),
                        else_target: slow,
                        else_args: Vec::new(),
                    },
                    true,
                );
                let tagged = self.fresh(ValType::SmallInt);
                self.push(
                    Vec::new(),
                    vec![SsaInst::UnOp {
                        dst: tagged,
                        op: PrimOp::ExactFromSmall,
                        kind: IntKind::Unresolved,
                        arg: result,
                    }],
                    SsaTerm::Br {
                        target: after,
                        args: vec![tagged],
                    },
                    true,
                );
                let result = self.call(&mut call, f, regs);
                self.push(
                    Vec::new(),
                    call,
                    SsaTerm::Br {
                        target: after,
                        args: vec![result],
                    },
                    true,
                );
                self.vreg_types[site.dst] = ValType::SmallInt;
            }
        }
    }

    fn call(&mut self, insts: &mut Vec<SsaInst>, f: ExactFn, args: Vec<VReg>) -> VReg {
        self.used.insert(f);
        let dst = self.fresh(f.result());
        insts.push(SsaInst::Call {
            dst,
            func: f.function(),
            args,
        });
        dst
    }

    /// The function for `op`, the 64-bit result on immediates, and whether that is right and
    /// fits in 63 bits.
    fn compute(
        &mut self,
        insts: &mut Vec<SsaInst>,
        op: Op,
        values: &[VReg],
    ) -> (ExactFn, VReg, VReg) {
        let (f, prim, x, y) = match op {
            Op::Neg(_) => {
                let zero = self.int(insts, 0);
                (ExactFn::Neg, PrimOp::Sub, zero, values[0])
            }
            Op::Arith(PrimOp::Sub, ..) => (ExactFn::Sub, PrimOp::Sub, values[0], values[1]),
            Op::Arith(PrimOp::Mul, ..) => (ExactFn::Mul, PrimOp::Mul, values[0], values[1]),
            Op::Arith(..) | Op::Compare(..) => (ExactFn::Add, PrimOp::Add, values[0], values[1]),
        };
        // The 64-bit product wraps unless both factors have 32 bits.
        let in_range = (f == ExactFn::Mul).then(|| {
            let x = self.fits_32(insts, x);
            let y = self.fits_32(insts, y);
            self.binary(insts, PrimOp::BitAnd, x, y)
        });
        let result = self.binary(insts, prim, x, y);
        let mut fits = self.fits(insts, result);
        if let Some(in_range) = in_range {
            fits = self.binary(insts, PrimOp::BitAnd, in_range, fits);
        }
        (f, result, fits)
    }
}
