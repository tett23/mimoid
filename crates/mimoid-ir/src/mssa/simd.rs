//! Loop auto-vectorization on typed mSSA (ADR 0098).
//!
//! The pass runs after type inference and before uniform boxing, so every scalar value it reads
//! has a final representation. A counted loop `bb0 -> bb1 -> body -> bb1` is copied into a
//! bottom-tested vector loop in front of the untouched scalar loop:
//!
//! ```text
//! bb0: enough iterations -> guards | skip        skip -> bb1
//! guards: ranges, bounds, aliases -> pre | skip   pre: splats, identities -> loop
//! loop(iv, accs, ivs): compute, check elements -> store | exit
//! store: SimdStore..., next iv -> loop | exit
//! exit(iv, accs): reduce, merge -> bb1 (scalar loop finishes the remaining iterations)
//! ```
//!
//! Array elements are uniform words. The vector loop only handles tagged 63-bit immediates; an
//! iteration that reads, overwrites, or would produce anything else leaves for the scalar loop
//! before it stores.
//!
//! With `SimdOptions::unroll`, an array loop handles two vectors per check, and `mid(iv, accs)`
//! between the loop and the exit runs one more single-vector iteration when it fits.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IvDirection {
    Up,
    Down,
}

#[derive(Debug, Clone)]
struct Reduction {
    param_idx: usize,
    kind: SimdReduceKind,
    op: PrimOp,
    /// The value combined into the accumulator each iteration.
    val: VReg,
}

#[derive(Debug, Clone)]
struct CountedLoop {
    entry_args: Vec<VReg>,
    hdr_params: Vec<VReg>,
    body_bb: BlockId,
    iv: VReg,
    iv_idx: usize,
    limit: VReg,
    dir: IvDirection,
    reductions: Vec<Reduction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unroll {
    Never,
    /// Loops without memory accesses, which only gain a larger loop body.
    Arithmetic,
    /// Also array loops, which get a second loop body for a single remaining vector.
    Always,
}

/// Starts the name of a function that holds the vector loop of another one.
pub const VECTOR_LOOP_PREFIX: &str = "__mimoid_simd_";

/// Which vector loops to move to a function of their own, so that a short loop pays for one
/// comparison only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Never,
    /// Loops of functions that only take untagged integers, which a tail call can pass on.
    Integers,
    /// Also loops that only read arrays. WebAssembly engines inline a small function
    /// into its callers, and a vector loop would make it too large for that.
    Arrays,
}

/// How to vectorize for one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimdOptions {
    pub width: SimdWidth,
    /// Handle two vectors per iteration of the vector loop.
    pub unroll: Unroll,
    /// Put the vector loop before the scalar one, which keeps the values it needs out of the
    /// registers of the scalar loop. Fuel accounting charges backward branches and needs the
    /// other order.
    pub in_front: bool,
    pub split: Split,
    /// Iterations below which a loop over untagged integers alone stays scalar.
    pub min_cheap: i64,
}

impl From<SimdWidth> for SimdOptions {
    fn from(width: SimdWidth) -> Self {
        Self {
            width,
            unroll: Unroll::Never,
            in_front: false,
            split: Split::Never,
            min_cheap: 8,
        }
    }
}

/// Number of vector registers a native backend can hold live at once for `width`.
#[must_use]
pub const fn simd_reg_count(width: SimdWidth) -> usize {
    match width {
        SimdWidth::W128 => 22,
        SimdWidth::W256 => 14,
    }
}

const fn lane_count(width: SimdWidth, elem: SimdElem) -> i64 {
    match (width, elem) {
        (SimdWidth::W128, SimdElem::I64 | SimdElem::F64) => 2,
        (SimdWidth::W128, SimdElem::I32) | (SimdWidth::W256, SimdElem::I64 | SimdElem::F64) => 4,
        (SimdWidth::W256, SimdElem::I32) => 8,
        (SimdWidth::W128, SimdElem::I8) => 16,
        (SimdWidth::W256, SimdElem::I8) => 32,
    }
}

/// Vectorizes the counted loop of `func` when every value it needs has a vector form that is
/// bit-identical to the scalar one; otherwise leaves `func` unchanged.
pub fn vectorize_loops_ssa(
    func: &mut SsaFunc,
    options: impl Into<SimdOptions>,
    stats: &mut OptimizationStats,
) {
    vectorize_or_split(func, options.into(), stats, &mut |_| {
        unreachable!("not split")
    });
}

/// Like [`vectorize_loops_ssa`] for every function of `funcs`, except that `SimdOptions::split`
/// appends the vector loops as functions of their own. Returns the index of the function that
/// each new one comes from.
pub(super) fn vectorize_program(
    funcs: &mut Vec<SsaFunc>,
    options: SimdOptions,
    stats: &mut OptimizationStats,
    names: &mut SymTable,
) -> Vec<usize> {
    let mut name_for = |name: &str| {
        let mut cand = format!("{VECTOR_LOOP_PREFIX}{name}");
        while names.get(&cand).is_some() {
            cand.push('_');
        }
        names.intern(&cand);
        cand
    };
    let mut from = Vec::new();
    let mut added = Vec::new();
    for (i, func) in funcs.iter_mut().enumerate() {
        if let Some(vector) = vectorize_or_split(func, options, stats, &mut name_for) {
            from.push(i);
            added.push(vector);
        }
    }
    funcs.extend(added);
    from
}

fn vectorize_or_split(
    func: &mut SsaFunc,
    mut options: SimdOptions,
    stats: &mut OptimizationStats,
    name_for: &mut dyn FnMut(&str) -> String,
) -> Option<SsaFunc> {
    let lp = match_counted_loop(func)?;
    let can_split = is_untagged(func, &lp)
        && (takes_integers(func)
            || options.split == Split::Arrays && !writes_memory(&func.blocks[lp.body_bb]))
        && !func.returns_bounce
        && func.step_func.is_none();
    if !can_split {
        options.split = Split::Never;
    }
    if func.vreg_types.len() < func.num_vregs {
        func.vreg_types.resize(func.num_vregs, ValType::Unknown);
    }
    // Unrolling and hoisting loop-invariant splats both take registers. Give them up in turn when
    // the loop does not fit.
    let single = SimdOptions {
        unroll: Unroll::Never,
        ..options
    };
    for (options, hoist) in [(options, true), (single, true), (single, false)] {
        let vec = Emitter::build(func, &lp, options, hoist)?;
        let mut candidate = vec.install(func);
        if options.in_front {
            let (scalar, vector) = (func.blocks.len(), candidate.blocks.len());
            move_blocks_behind_entry(&mut candidate, scalar..vector);
        }
        if assign_simd_regs(&candidate, simd_reg_count(options.width)).is_some() {
            debug_assert_eq!(verify_ssa_dominance(&candidate), Ok(()));
            stats.vectorized_loops += 1;
            if options.split == Split::Never {
                *func = candidate;
                return None;
            }
            candidate.name = name_for(&func.name);
            candidate.is_pub = false;
            call_when_long(func, &candidate);
            // The two blocks of the call are in front of the loop now.
            if options.split == Split::Integers {
                let copies = match options.width {
                    SimdWidth::W128 => 2,
                    // x86_64 would spill the accumulator between two iterations.
                    SimdWidth::W256 => 1,
                };
                unroll_scalar(func, &lp, 3, lp.body_bb + 2, copies);
            }
            debug_assert_eq!(verify_ssa_dominance(func), Ok(()));
            return Some(candidate);
        }
    }
    None
}

/// Lets a scalar loop, whose block `header` tests the iterations, run `copies` of them between two
/// backward branches and test at the end of each. Otherwise an iteration takes two branches. On an
/// Apple M1 Max the first backward branch of a call also costs about four iterations.
fn unroll_scalar(
    func: &mut SsaFunc,
    lp: &CountedLoop,
    header: BlockId,
    body: BlockId,
    copies: usize,
) {
    let SsaBlock {
        params: old,
        insts: test,
        term,
        ..
    } = func.blocks[header].clone();
    let SsaBlock {
        insts: mut work,
        term: latch,
        ..
    } = func.blocks[body].clone();
    let (
        SsaTerm::CondBr {
            cond,
            then_target,
            else_target,
            ..
        },
        SsaTerm::Br { args: back, .. },
    ) = (term, latch)
    else {
        unreachable!("the header tests the iterations and the body returns to it");
    };
    let continue_on_then = then_target == body;
    let exit = if continue_on_then {
        else_target
    } else {
        then_target
    };
    // The header tests before the first iteration only, so nothing may read its values later.
    let tested: BTreeSet<VReg> = test.iter().filter_map(inst_dst).collect();
    let mut reads_test = back.iter().any(|v| tested.contains(v));
    for inst in &mut work {
        rewrite_inst_uses_with(inst, |v| reads_test |= tested.contains(v));
    }
    if reads_test {
        return;
    }
    // Stepping the induction value last lets both of its values share a register.
    let next_iv = back[lp.iv_idx];
    if let Some(at) = work.iter().position(|i| inst_dst(i) == Some(next_iv)) {
        let mut read = false;
        for inst in &mut work[at + 1..] {
            rewrite_inst_uses_with(inst, |v| read |= *v == next_iv);
        }
        if !read {
            work[at..].rotate_left(1);
        }
    }

    let mut fresh = |like: VReg| {
        let v = func.num_vregs;
        func.num_vregs += 1;
        func.vreg_types.push(func.vreg_types[like]);
        v
    };
    let mut copy = |insts: &[SsaInst], map: &mut BTreeMap<VReg, VReg>, to: &mut Vec<SsaInst>| {
        for inst in insts {
            let mut inst = inst.clone();
            rewrite_inst_uses(&mut inst, map);
            if let Some(dst) = inst_dst_mut(&mut inst) {
                let new = fresh(*dst);
                map.insert(std::mem::replace(dst, new), new);
            }
            to.push(inst);
        }
    };
    let bind = |values: &[VReg]| -> BTreeMap<VReg, VReg> {
        old.iter().copied().zip(values.iter().copied()).collect()
    };
    let mut iterations = Vec::new();
    let mut values = old.clone();
    for _ in 0..copies {
        let mut insts = Vec::new();
        let mut map = bind(&values);
        copy(&work, &mut map, &mut insts);
        values = back.iter().map(|v| *map.get(v).unwrap_or(v)).collect();
        let mut map = bind(&values);
        copy(&test, &mut map, &mut insts);
        iterations.push((insts, map[&cond], values.clone()));
    }
    let params: Vec<VReg> = old.iter().map(|&p| fresh(p)).collect();
    let here = bind(&params);

    let first_copy = func.blocks.len();
    let returned = match func.blocks[exit].term {
        SsaTerm::Return { val } if func.blocks[exit].insts.is_empty() => Some(val),
        _ => None,
    };
    let first_return = first_copy + copies - 1;
    let mut returns = Vec::new();
    for (n, (mut insts, cond, mut values)) in iterations.into_iter().enumerate() {
        for inst in &mut insts {
            rewrite_inst_uses(inst, &here);
        }
        for v in &mut values {
            *v = *here.get(v).unwrap_or(v);
        }
        let id = if n == 0 { body } else { first_copy + n - 1 };
        let to_next = if n + 1 == copies {
            (body, values.clone())
        } else {
            (first_copy + n, Vec::new())
        };
        // An exit that only returns is repeated. Any other one is reached through the header.
        let to_exit = match returned {
            Some(val) => {
                let id = first_return + n;
                returns.push(SsaBlock {
                    id,
                    params: Vec::new(),
                    insts: Vec::new(),
                    term: SsaTerm::Return {
                        val: *bind(&values).get(&val).unwrap_or(&val),
                    },
                });
                (id, Vec::new())
            }
            None => (header, values),
        };
        let block = SsaBlock {
            id,
            params: if n == 0 { params.clone() } else { Vec::new() },
            insts,
            term: branch(cond, continue_on_then, to_next, to_exit),
        };
        if n == 0 {
            func.blocks[body] = block;
        } else {
            func.blocks.push(block);
        }
    }
    func.blocks.extend(returns);
    func.blocks[header].term = branch(cond, continue_on_then, (body, old), (exit, Vec::new()));

    // Every iteration falls through to the next one.
    let run: Vec<BlockId> = std::iter::once(body)
        .chain(first_copy..first_return)
        .collect();
    let rest = (header + 1..func.blocks.len()).filter(|id| !run.contains(id));
    let order: Vec<BlockId> = (0..=header)
        .chain(run.iter().copied())
        .chain(rest)
        .collect();
    reorder_blocks(func, &order);
}

/// A branch to `on` when `cond` equals `when`, and to `off` otherwise.
fn branch(cond: VReg, when: bool, on: (BlockId, Vec<VReg>), off: (BlockId, Vec<VReg>)) -> SsaTerm {
    let ((then_target, then_args), (else_target, else_args)) =
        if when { (on, off) } else { (off, on) };
    SsaTerm::CondBr {
        cond,
        then_target,
        then_args,
        else_target,
        else_args,
    }
}

/// Makes `func`, a scalar loop, continue in `vector` when block 0 of `vector` enters its vector
/// loop.
fn call_when_long(func: &mut SsaFunc, vector: &SsaFunc) {
    let SsaTerm::CondBr { cond, .. } = vector.blocks[0].term else {
        unreachable!("block 0 counts the iterations");
    };
    func.blocks[0].insts.clone_from(&vector.blocks[0].insts);
    // The registers that block 0 adds precede those of the vector loop.
    func.num_vregs = func.blocks[0]
        .insts
        .iter()
        .filter_map(inst_dst)
        .fold(func.num_vregs, |n, v| n.max(v + 1));
    func.vreg_types = vector.vreg_types[..func.num_vregs].to_vec();
    let mut insts = Vec::new();
    let call = if takes_integers(func) {
        SsaTerm::TailCall {
            func: vector.name.clone(),
            args: func.params.clone(),
        }
    } else {
        // An array argument of a tail call would no longer be borrowed.
        let dst = func.num_vregs;
        func.num_vregs += 1;
        let returned = func.blocks.iter().find_map(|bb| match bb.term {
            SsaTerm::Return { val } => Some(type_of(func, val)),
            _ => None,
        });
        func.vreg_types.push(returned.unwrap_or(ValType::Unknown));
        insts.push(SsaInst::Call {
            dst,
            func: vector.name.clone(),
            args: func.params.clone(),
        });
        SsaTerm::Return { val: dst }
    };
    let call_id = func.blocks.len();
    let short = SsaTerm::CondBr {
        cond,
        then_target: call_id,
        then_args: Vec::new(),
        else_target: call_id + 1,
        else_args: Vec::new(),
    };
    let enter = std::mem::replace(&mut func.blocks[0].term, short);
    for (id, insts, term) in [(call_id, insts, call), (call_id + 1, Vec::new(), enter)] {
        func.blocks.push(SsaBlock {
            id,
            params: Vec::new(),
            insts,
            term,
        });
    }
    move_blocks_behind_entry(func, call_id..call_id + 2);
}

fn type_of(func: &SsaFunc, v: VReg) -> ValType {
    func.vreg_types.get(v).copied().unwrap_or(ValType::Unknown)
}

fn writes_memory(bb: &SsaBlock) -> bool {
    bb.insts.iter().any(|inst| {
        matches!(
            inst,
            SsaInst::TriOp {
                op: PrimOp::ArraySet | PrimOp::BytesSet,
                ..
            }
        )
    })
}

fn takes_integers(func: &SsaFunc) -> bool {
    func.params
        .iter()
        .all(|&p| type_of(func, p) == ValType::Scalar)
}

/// Whether the loop only carries untagged integers.
fn is_untagged(func: &SsaFunc, lp: &CountedLoop) -> bool {
    let untagged = |&p: &VReg| type_of(func, p) == ValType::Scalar;
    lp.hdr_params.iter().all(untagged)
}

/// Whether arithmetic on `v` is wrapping 64-bit integer arithmetic.
fn is_int(func: &SsaFunc, v: VReg) -> bool {
    matches!(
        type_of(func, v),
        ValType::Scalar | ValType::Unknown | ValType::TaggedImm63
    )
}

fn match_counted_loop(func: &SsaFunc) -> Option<CountedLoop> {
    if func.blocks.len() < 3 {
        return None;
    }
    let SsaTerm::Br {
        target: 1,
        args: entry_args,
    } = &func.blocks[0].term
    else {
        return None;
    };
    let hdr_params = &func.blocks[1].params;
    if entry_args.len() != hdr_params.len() {
        return None;
    }
    let SsaTerm::CondBr {
        cond,
        then_target,
        then_args,
        else_target,
        else_args,
    } = &func.blocks[1].term
    else {
        return None;
    };
    if !then_args.is_empty() || !else_args.is_empty() || then_target == else_target {
        return None;
    }
    let is_latch = |b: BlockId| {
        b > 1
            && b < func.blocks.len()
            && matches!(func.blocks[b].term, SsaTerm::Br { target: 1, .. })
    };
    let (body_bb, continue_on_then) = if is_latch(*then_target) {
        (*then_target, true)
    } else if is_latch(*else_target) {
        (*else_target, false)
    } else {
        return None;
    };
    let SsaTerm::Br {
        args: back_args, ..
    } = &func.blocks[body_bb].term
    else {
        return None;
    };
    if back_args.len() != hdr_params.len() || !func.blocks[body_bb].params.is_empty() {
        return None;
    }
    // bb0 and body_bb are the only predecessors of bb1, and bb1 the only one of body_bb.
    for (idx, bb) in func.blocks.iter().enumerate() {
        let targets = term_targets(&bb.term);
        if (idx != 0 && idx != body_bb && targets.contains(&1))
            || (idx != 1 && targets.contains(&body_bb))
        {
            return None;
        }
    }

    let mut consts: BTreeMap<VReg, i64> = BTreeMap::new();
    for bb in [0, 1, body_bb] {
        for inst in &func.blocks[bb].insts {
            if let SsaInst::ConstInt { dst, val } = inst {
                consts.insert(*dst, *val);
            }
        }
    }
    let is_const = |v: &VReg, c: i64| consts.get(v) == Some(&c);
    let find_binop = |bb: BlockId, v: VReg| {
        func.blocks[bb].insts.iter().find_map(|inst| match inst {
            SsaInst::BinOp { dst, op, lhs, rhs } if *dst == v => Some((*op, *lhs, *rhs)),
            _ => None,
        })
    };

    let (cmp, lhs, rhs) = find_binop(1, *cond)?;
    let (iv, limit, dir) = match (cmp, continue_on_then) {
        (PrimOp::Lt, true) if hdr_params.contains(&lhs) => (lhs, rhs, IvDirection::Up),
        (PrimOp::Eq, false) if hdr_params.contains(&lhs) && is_const(&rhs, 0) => {
            (lhs, rhs, IvDirection::Down)
        }
        (PrimOp::Eq, false) if hdr_params.contains(&rhs) && is_const(&lhs, 0) => {
            (rhs, lhs, IvDirection::Down)
        }
        (PrimOp::Gt, true) if hdr_params.contains(&lhs) && is_const(&rhs, 0) => {
            (lhs, rhs, IvDirection::Down)
        }
        _ => return None,
    };
    if !is_int(func, iv) || !is_int(func, limit) {
        return None;
    }
    let iv_idx = hdr_params.iter().position(|&p| p == iv)?;
    let (step_op, step_lhs, step_rhs) =
        find_binop(body_bb, back_args[iv_idx]).or_else(|| find_binop(1, back_args[iv_idx]))?;
    let steps_by_one = match (dir, step_op) {
        (IvDirection::Up, PrimOp::Add) => {
            (step_lhs == iv && is_const(&step_rhs, 1)) || (step_rhs == iv && is_const(&step_lhs, 1))
        }
        (IvDirection::Down, PrimOp::Sub) => step_lhs == iv && is_const(&step_rhs, 1),
        _ => false,
    };
    if !steps_by_one {
        return None;
    }

    let mut reductions = Vec::new();
    for (i, (&p, &next)) in hdr_params.iter().zip(back_args).enumerate() {
        if i == iv_idx || next == p {
            continue;
        }
        let (op, lhs, rhs) = find_binop(body_bb, next)?;
        let kind = match op {
            PrimOp::Add => SimdReduceKind::Add,
            PrimOp::BitAnd => SimdReduceKind::BitAnd,
            PrimOp::BitOr => SimdReduceKind::BitOr,
            PrimOp::BitXor => SimdReduceKind::BitXor,
            _ => return None,
        };
        let val = match (lhs == p, rhs == p) {
            (true, false) => rhs,
            (false, true) => lhs,
            _ => return None,
        };
        if ![p, next, entry_args[i]].iter().all(|&v| is_int(func, v)) {
            return None;
        }
        reductions.push(Reduction {
            param_idx: i,
            kind,
            op,
            val,
        });
    }
    if !is_int(func, entry_args[iv_idx]) || !is_int(func, back_args[iv_idx]) {
        return None;
    }
    Some(CountedLoop {
        entry_args: entry_args.clone(),
        hdr_params: hdr_params.clone(),
        body_bb,
        iv,
        iv_idx,
        limit,
        dir,
        reductions,
    })
}

/// Loop-invariant scalars that must hold a value in range for a fact to be true.
type Guards = BTreeSet<VReg>;

/// A vector value and what is known about how its lanes relate to the scalar values.
#[derive(Debug, Clone)]
struct VecVal {
    vec: VReg,
    /// The uniform words this value was loaded from, when it is an unchanged array element.
    raw: Option<VReg>,
    /// `Some` when every lane fits a tagged immediate, given the guards. 64-bit lanes only.
    fits63: Option<Guards>,
    /// `Some((hi, guards))` when each scalar value is in `0..=hi` with `hi <= 255`, so that the
    /// zero-extended lane equals it. Without this, only the low 8 bits agree. 8-bit lanes only.
    byte: Option<(i64, Guards)>,
}

/// The vector `2 * v + odd`: the uniform word of `v` when `odd`, and one bit short of it when not.
/// Exact only where `v` fits a tagged immediate.
#[derive(Debug, Clone, Copy)]
struct Word {
    vec: VReg,
    odd: bool,
}

enum InvariantRange {
    Imm63,
    Byte,
}

struct Emitter<'a> {
    func: &'a SsaFunc,
    lp: &'a CountedLoop,
    width: SimdWidth,
    elem: SimdElem,
    has_mem: bool,
    hoist: bool,
    /// Follow an unrolled loop with an iteration for one more vector.
    tail: bool,
    min_cheap: i64,
    next_vreg: VReg,
    new_types: Vec<ValType>,
    defs: BTreeMap<VReg, &'a SsaInst>,
    outside: BTreeSet<VReg>,
    /// What bb0 evaluates to see whether the loop runs long enough.
    gate: Vec<SsaInst>,
    entry: Vec<SsaInst>,
    conds: Vec<VReg>,
    /// Integers that must not be negative, which cost less to combine than `conds`.
    signs: Vec<VReg>,
    pre: Vec<SsaInst>,
    body: Vec<SsaInst>,
    decoded: BTreeMap<VReg, VReg>,
    const_splats: BTreeMap<i64, VReg>,
    invariant_splats: BTreeMap<VReg, VReg>,
    ranged: BTreeSet<VReg>,
    /// `2 * v` for the splats of `invariant_splats`.
    doubled_splats: BTreeMap<VReg, VReg>,
    values: BTreeMap<VReg, VecVal>,
    words: BTreeMap<VReg, Word>,
    raw_loads: BTreeMap<VReg, VReg>,
    /// Loaded words whose tags `fold_tags` has not seen.
    unchecked: Vec<VReg>,
    arrays: BTreeSet<VReg>,
    reads: BTreeSet<VReg>,
    writes: BTreeSet<VReg>,
    iv: VReg,
    vec_iv: Option<VReg>,
    /// Lanes between `iv` and the first lane of the vectors being emitted.
    offset: i64,
    iota: Option<VReg>,
    depth: usize,
}

/// One vector iteration, whose instructions are in `Emitter::body`.
struct Iteration {
    ok: Option<VReg>,
    stores: Vec<SsaInst>,
    acc_next: Vec<VReg>,
    acc_elems: Vec<SimdElem>,
}

struct VectorLoop {
    blocks: Vec<SsaBlock>,
    gate: Vec<SsaInst>,
    enter: VReg,
    num_vregs: usize,
    new_types: Vec<ValType>,
}

const MAX_EXPR_DEPTH: usize = 64;

impl<'a> Emitter<'a> {
    fn build(
        func: &'a SsaFunc,
        lp: &'a CountedLoop,
        SimdOptions {
            width,
            unroll,
            min_cheap,
            ..
        }: SimdOptions,
        hoist: bool,
    ) -> Option<VectorLoop> {
        let mut defs = BTreeMap::new();
        let mut elem = None;
        let mut stores = Vec::new();
        for inst in func.blocks[1]
            .insts
            .iter()
            .chain(&func.blocks[lp.body_bb].insts)
        {
            let mem_elem = match inst {
                SsaInst::ConstInt { .. } | SsaInst::ConstBool { .. } | SsaInst::Copy { .. } => None,
                SsaInst::BinOp { op, .. } => match op {
                    PrimOp::ArrayGet => Some(SimdElem::I64),
                    PrimOp::BytesGet => Some(SimdElem::I8),
                    PrimOp::Add
                    | PrimOp::Sub
                    | PrimOp::Mul
                    | PrimOp::BitAnd
                    | PrimOp::BitOr
                    | PrimOp::BitXor
                    | PrimOp::Lt
                    | PrimOp::Eq
                    | PrimOp::Gt => None,
                    _ => return None,
                },
                SsaInst::TriOp {
                    op: op @ (PrimOp::ArraySet | PrimOp::BytesSet),
                    arg0,
                    arg1,
                    arg2,
                    ..
                } => {
                    stores.push((*arg0, *arg1, *arg2));
                    Some(if *op == PrimOp::BytesSet {
                        SimdElem::I8
                    } else {
                        SimdElem::I64
                    })
                }
                _ => return None,
            };
            if mem_elem.is_some() {
                if elem.is_some() && elem != mem_elem {
                    return None;
                }
                elem = mem_elem;
            }
            if let Some(d) = inst_dst(inst) {
                defs.insert(d, inst);
            }
        }
        let has_mem = elem.is_some();
        if (has_mem && lp.dir != IvDirection::Up) || (stores.is_empty() && lp.reductions.is_empty())
        {
            return None;
        }
        // Without 64-bit vector multiplication, scalar arithmetic on untagged integers is faster.
        let scalar_mul = |inst: &&SsaInst| match inst {
            SsaInst::BinOp {
                op: PrimOp::Mul,
                lhs,
                rhs,
                ..
            } => [lhs, rhs]
                .iter()
                .all(|v| type_of(func, **v) == ValType::Scalar),
            _ => false,
        };
        if !has_mem && defs.values().any(scalar_mul) {
            return None;
        }
        // A store in the loop header also runs on the final, exiting evaluation.
        if func.blocks[1]
            .insts
            .iter()
            .any(|i| matches!(i, SsaInst::TriOp { .. }))
        {
            return None;
        }

        let outside = func
            .params
            .iter()
            .copied()
            .chain(func.blocks[0].insts.iter().filter_map(inst_dst))
            .collect();
        let mut e = Emitter {
            func,
            lp,
            width,
            elem: elem.unwrap_or(SimdElem::I64),
            has_mem,
            hoist,
            tail: unroll == Unroll::Always,
            min_cheap,
            next_vreg: func.num_vregs,
            new_types: Vec::new(),
            defs,
            outside,
            gate: Vec::new(),
            entry: Vec::new(),
            conds: Vec::new(),
            signs: Vec::new(),
            pre: Vec::new(),
            body: Vec::new(),
            decoded: BTreeMap::new(),
            const_splats: BTreeMap::new(),
            invariant_splats: BTreeMap::new(),
            ranged: BTreeSet::new(),
            doubled_splats: BTreeMap::new(),
            values: BTreeMap::new(),
            words: BTreeMap::new(),
            raw_loads: BTreeMap::new(),
            unchecked: Vec::new(),
            arrays: BTreeSet::new(),
            reads: BTreeSet::new(),
            writes: BTreeSet::new(),
            iv: 0,
            vec_iv: None,
            offset: 0,
            iota: None,
            depth: 0,
        };
        let unroll = match elem {
            None => unroll != Unroll::Never,
            Some(SimdElem::I64) => unroll == Unroll::Always,
            Some(_) => false,
        };
        e.emit(&stores, if unroll { 2 } else { 1 })
    }

    fn fresh(&mut self, ty: ValType) -> VReg {
        let v = self.next_vreg;
        self.next_vreg += 1;
        self.new_types.push(ty);
        v
    }

    fn fresh_vec(&mut self) -> VReg {
        self.fresh(match self.width {
            SimdWidth::W128 => ValType::Simd128,
            SimdWidth::W256 => ValType::Simd256,
        })
    }

    fn entry_const(&mut self, val: i64) -> VReg {
        let dst = self.fresh(ValType::Scalar);
        self.entry.push(SsaInst::ConstInt { dst, val });
        dst
    }

    fn entry_binop(&mut self, op: PrimOp, lhs: VReg, rhs: VReg) -> VReg {
        let dst = self.fresh(ValType::Scalar);
        self.entry.push(SsaInst::BinOp { dst, op, lhs, rhs });
        dst
    }

    fn guard(&mut self, op: PrimOp, lhs: VReg, rhs: VReg) {
        let c = self.entry_binop(op, lhs, rhs);
        self.conds.push(c);
    }

    /// The scalar value of loop-invariant `v`, decoded in bb0 without assuming the loop runs.
    fn entry_int(&mut self, v: VReg) -> VReg {
        if type_of(self.func, v) == ValType::Scalar {
            return v;
        }
        if let Some(&d) = self.decoded.get(&v) {
            return d;
        }
        let dst = self.fresh(ValType::Scalar);
        self.entry.push(SsaInst::DecodeBits { dst, src: v });
        self.decoded.insert(v, dst);
        dst
    }

    /// `v` without looking at boxed integers, which come out as a large value of either sign.
    fn entry_quick_int(&mut self, v: VReg) -> VReg {
        if type_of(self.func, v) == ValType::Scalar {
            return v;
        }
        let dst = self.fresh(ValType::Scalar);
        self.entry.push(SsaInst::UntagImm63 { dst, src: v });
        dst
    }

    /// Maps a loop-invariant value to the value that is available in bb0.
    fn invariant_source(&self, v: VReg) -> Option<VReg> {
        if self.outside.contains(&v) {
            return Some(v);
        }
        let i = self.lp.hdr_params.iter().position(|&p| p == v)?;
        let is_carried = i == self.lp.iv_idx || self.lp.reductions.iter().any(|r| r.param_idx == i);
        (!is_carried).then(|| self.lp.entry_args[i])
    }

    fn body_binop(&mut self, elem: SimdElem, op: SimdBinOpKind, lhs: VReg, rhs: VReg) -> VReg {
        let dst = self.fresh_vec();
        self.body.push(SsaInst::SimdBinOp {
            dst,
            width: self.width,
            elem,
            op,
            lhs,
            rhs,
        });
        dst
    }

    fn push_splat(&mut self, elem: SimdElem, scalar: VReg, in_pre: bool) -> VReg {
        let dst = self.fresh_vec();
        let inst = SsaInst::SimdSplat {
            dst,
            width: self.width,
            elem,
            scalar,
        };
        if in_pre {
            self.pre.push(inst);
        } else {
            self.body.push(inst);
        }
        dst
    }

    fn splat_const(&mut self, val: i64) -> VReg {
        if let Some(&v) = self.const_splats.get(&val) {
            return v;
        }
        let c = self.fresh(ValType::Scalar);
        let inst = SsaInst::ConstInt { dst: c, val };
        if self.hoist {
            self.pre.push(inst);
        } else {
            self.body.push(inst);
        }
        let v = self.push_splat(self.elem, c, self.hoist);
        self.const_splats.insert(val, v);
        v
    }

    /// The header size plus the bytes that `offset` skips.
    fn displacement(&self) -> u32 {
        // Only 64-bit lanes are unrolled.
        16 + 8 * u32::try_from(self.offset).expect("small offset")
    }

    fn load(&mut self, array: VReg) -> Option<VReg> {
        let base = self.invariant_source(array)?;
        if let Some(&v) = self.raw_loads.get(&base) {
            return Some(v);
        }
        self.arrays.insert(base);
        let dst = self.fresh_vec();
        self.body.push(SsaInst::SimdLoad {
            dst,
            width: self.width,
            elem: self.elem,
            base_ptr: base,
            index: self.iv,
            header_bytes: self.displacement(),
        });
        self.raw_loads.insert(base, dst);
        self.unchecked.push(dst);
        Some(dst)
    }

    fn value(&mut self, v: VReg) -> Option<VecVal> {
        if let Some(val) = self.values.get(&v) {
            return Some(val.clone());
        }
        if !is_int(self.func, v) || self.depth >= MAX_EXPR_DEPTH {
            return None;
        }
        self.depth += 1;
        let val = self.value_uncached(v);
        self.depth -= 1;
        let val = val?;
        self.values.insert(v, val.clone());
        Some(val)
    }

    fn constant(&mut self, c: i64) -> VecVal {
        VecVal {
            vec: self.splat_const(c),
            raw: None,
            fits63: boxing::fits_signed_i63(c).then(Guards::new),
            byte: (0..=255).contains(&c).then(|| (c, Guards::new())),
        }
    }

    fn value_uncached(&mut self, v: VReg) -> Option<VecVal> {
        if v == self.lp.iv {
            if self.elem != SimdElem::I64 {
                return None;
            }
            let vec = match self.vec_iv {
                Some(vec) => vec,
                None => {
                    let vec = self.fresh_vec();
                    self.vec_iv = Some(vec);
                    vec
                }
            };
            let vec = if self.offset == 0 {
                vec
            } else {
                let skip = self.splat_const(self.offset);
                let op = match self.lp.dir {
                    IvDirection::Up => SimdBinOpKind::Add,
                    IvDirection::Down => SimdBinOpKind::Sub,
                };
                self.body_binop(SimdElem::I64, op, vec, skip)
            };
            // Loops that store have `0 <= iv < len`.
            return Some(VecVal {
                vec,
                raw: None,
                fits63: Some(Guards::new()),
                byte: None,
            });
        }
        let Some(&inst) = self.defs.get(&v) else {
            let src = self.invariant_source(v)?;
            if !is_int(self.func, src) {
                return None;
            }
            let scalar = self.entry_int(src);
            let vec = match self.invariant_splats.get(&scalar) {
                Some(&vec) => vec,
                None => {
                    let vec = self.push_splat(self.elem, scalar, self.hoist);
                    self.invariant_splats.insert(scalar, vec);
                    vec
                }
            };
            let guards = Guards::from([scalar]);
            return Some(VecVal {
                vec,
                raw: None,
                fits63: Some(guards.clone()),
                byte: Some((255, guards)),
            });
        };
        match inst {
            SsaInst::ConstInt { val, .. } => Some(self.constant(*val)),
            SsaInst::ConstBool { val, .. } => Some(self.constant(i64::from(*val))),
            SsaInst::Copy { src, .. } => self.value(*src),
            SsaInst::BinOp {
                op: PrimOp::ArrayGet | PrimOp::BytesGet,
                lhs,
                rhs,
                ..
            } => {
                if *rhs != self.lp.iv {
                    return None;
                }
                let raw = self.load(*lhs)?;
                self.reads.insert(self.invariant_source(*lhs)?);
                if self.elem == SimdElem::I8 {
                    return Some(VecVal {
                        vec: raw,
                        raw: None,
                        fits63: None,
                        byte: Some((255, Guards::new())),
                    });
                }
                Some(VecVal {
                    vec: self.body_binop(SimdElem::I64, SimdBinOpKind::Untag63, raw, raw),
                    raw: Some(raw),
                    fits63: Some(Guards::new()),
                    byte: None,
                })
            }
            SsaInst::BinOp { op, lhs, rhs, .. } => {
                let kind = match op {
                    PrimOp::Add => SimdBinOpKind::Add,
                    PrimOp::Sub => SimdBinOpKind::Sub,
                    PrimOp::Mul if self.elem == SimdElem::I64 => SimdBinOpKind::Mul,
                    PrimOp::BitAnd => SimdBinOpKind::BitAnd,
                    PrimOp::BitOr => SimdBinOpKind::BitOr,
                    PrimOp::BitXor => SimdBinOpKind::BitXor,
                    _ => return None,
                };
                let l = self.value(*lhs)?;
                let r = self.value(*rhs)?;
                let vec = self.body_binop(self.elem, kind, l.vec, r.vec);
                let union = |a: &Guards, b: &Guards| a.union(b).copied().collect::<Guards>();
                let is_bitwise = matches!(op, PrimOp::BitAnd | PrimOp::BitOr | PrimOp::BitXor);
                let fits63 = match (&l.fits63, &r.fits63) {
                    (Some(a), Some(b)) if is_bitwise => Some(union(a, b)),
                    _ => None,
                };
                let byte = match (op, &l.byte, &r.byte) {
                    // `s & t` is in `0..=hi` as soon as one side is.
                    (PrimOp::BitAnd, Some((a, g)), Some((_, h))) if g.len() <= h.len() => {
                        Some((*a, g.clone()))
                    }
                    (PrimOp::BitAnd, _, Some((a, g))) | (PrimOp::BitAnd, Some((a, g)), None) => {
                        Some((*a, g.clone()))
                    }
                    (PrimOp::BitOr | PrimOp::BitXor, Some((a, g)), Some((b, h))) => {
                        let bits = 64 - (a | b).leading_zeros();
                        Some(((1i64 << bits) - 1, union(g, h)))
                    }
                    (PrimOp::Add, Some((a, g)), Some((b, h))) if a + b <= 255 => {
                        Some((a + b, union(g, h)))
                    }
                    _ => None,
                };
                Some(VecVal {
                    vec,
                    raw: None,
                    fits63,
                    byte,
                })
            }
            _ => None,
        }
    }

    fn require_range(&mut self, guards: &Guards, range: &InvariantRange) {
        for &g in guards {
            if !self.ranged.insert(g) {
                continue;
            }
            match range {
                InvariantRange::Imm63 => {
                    // The top two bits agree.
                    let doubled = self.entry_binop(PrimOp::Add, g, g);
                    let differ = self.entry_binop(PrimOp::BitXor, g, doubled);
                    self.signs.push(differ);
                }
                InvariantRange::Byte => {
                    let max = self.entry_const(255);
                    let below = self.entry_binop(PrimOp::Sub, max, g);
                    self.signs.extend([g, below]);
                }
            }
        }
    }

    /// Emits the computation, checks, and stores for `copies` vectors starting at `iv`.
    fn iteration(
        &mut self,
        stores: &[(VReg, VReg, VReg)],
        copies: i64,
        iv: VReg,
        accs: &[VReg],
    ) -> Option<Iteration> {
        let lp = self.lp;
        self.iv = iv;
        self.vec_iv = None;
        if !self.hoist {
            self.const_splats.clear();
            self.invariant_splats.clear();
            self.doubled_splats.clear();
        }
        // With several copies their values are combined first, so that the accumulators only add
        // one operation to the loop-carried dependency.
        let mut red_vals: Vec<Option<VReg>> = vec![None; lp.reductions.len()];
        let mut acc_next = Vec::new();
        let mut acc_elems = Vec::new();
        let mut store_insts = Vec::new();
        let mut tags: Option<VReg> = None;
        let mut overflow: Option<VReg> = None;
        for copy in 0..copies {
            self.offset = copy * lane_count(self.width, self.elem);
            self.values.clear();
            self.words.clear();
            self.raw_loads.clear();
            self.unchecked.clear();

            for ((red, combined), &acc) in lp.reductions.iter().zip(&mut red_vals).zip(accs) {
                let val = self.value(red.val)?;
                if self.elem == SimdElem::I8 {
                    let (_, guards) = val.byte.as_ref()?;
                    self.require_range(guards, &InvariantRange::Byte);
                }
                let sum = match *combined {
                    Some(prev) => {
                        self.body_binop(self.elem, reduction_op(red.kind)?, prev, val.vec)
                    }
                    None => val.vec,
                };
                *combined = Some(sum);
                if copy + 1 == copies {
                    let widen = self.elem == SimdElem::I8 && red.kind == SimdReduceKind::Add;
                    let (elem, op) = if widen {
                        (SimdElem::I64, SimdBinOpKind::AddBytes)
                    } else {
                        (self.elem, reduction_op(red.kind)?)
                    };
                    acc_next.push(self.body_binop(elem, op, acc, sum));
                    acc_elems.push(elem);
                }
                self.fold_tags(&mut tags);
            }

            // Stores. All loads and checks come before the first store.
            for &(array, index, val) in stores {
                if index != lp.iv {
                    return None;
                }
                let base = self.invariant_source(array)?;
                let word = if self.elem == SimdElem::I8 {
                    self.value(val)?.vec
                } else {
                    self.uniform_word(val, &mut overflow)?
                };
                self.arrays.insert(base);
                self.writes.insert(base);
                store_insts.push(SsaInst::SimdStore {
                    width: self.width,
                    elem: self.elem,
                    base_ptr: base,
                    index: iv,
                    header_bytes: self.displacement(),
                    val: word,
                });
                if self.elem == SimdElem::I64 {
                    // The overwritten elements are checked too: they may own memory.
                    self.load(array)?;
                }
                self.fold_tags(&mut tags);
            }
        }

        // Every element read or overwritten must be an immediate, and so must every new one.
        let mut ok = None;
        if let Some(tags) = tags {
            let (kind, vec) = match overflow {
                Some(ov) => (
                    SimdReduceKind::AllNegative,
                    self.body_binop(SimdElem::I64, SimdBinOpKind::ImmOk, tags, ov),
                ),
                None => (SimdReduceKind::AllOdd, tags),
            };
            let dst = self.fresh(ValType::Scalar);
            self.body.push(SsaInst::SimdReduce {
                dst,
                width: self.width,
                elem: SimdElem::I64,
                op: kind,
                vec,
            });
            ok = Some(dst);
        }
        Some(Iteration {
            ok,
            stores: store_insts,
            acc_next,
            acc_elems,
        })
    }

    /// Combines the tags of the array elements loaded since the last call into `tags`.
    fn fold_tags(&mut self, tags: &mut Option<VReg>) {
        if self.elem != SimdElem::I64 {
            return;
        }
        for raw in std::mem::take(&mut self.unchecked) {
            *tags = Some(match *tags {
                Some(prev) => self.body_binop(SimdElem::I64, SimdBinOpKind::BitAnd, prev, raw),
                None => raw,
            });
        }
    }

    /// The array element for `val`; `overflow` gets its sign bit set in lanes where `val` does
    /// not fit an immediate.
    fn uniform_word(&mut self, val: VReg, overflow: &mut Option<VReg>) -> Option<VReg> {
        let val = self.resolve_copies(val);
        // An invariant of unknown type may be a pointer, which arithmetic never sees.
        if self.is_unknown_invariant(val) {
            return None;
        }
        let (word, new_overflow) = if let Some(word) = self.word(val) {
            (word, None)
        } else if let Some((word, ov)) = self.sum_word(val) {
            (word, Some(ov))
        } else {
            let vec = self.value(val)?.vec;
            let doubled = self.body_binop(SimdElem::I64, SimdBinOpKind::Add, vec, vec);
            let ov = self.body_binop(SimdElem::I64, SimdBinOpKind::BitXor, vec, doubled);
            let word = Word {
                vec: doubled,
                odd: false,
            };
            (word, Some(ov))
        };
        if let Some(ov) = new_overflow {
            *overflow = Some(match *overflow {
                Some(prev) => self.body_binop(SimdElem::I64, SimdBinOpKind::BitOr, prev, ov),
                None => ov,
            });
        }
        Some(if word.odd {
            word.vec
        } else {
            let one = self.splat_const(1);
            self.body_binop(SimdElem::I64, SimdBinOpKind::BitOr, word.vec, one)
        })
    }

    /// The word of a value that always fits an immediate, given range guards.
    fn word(&mut self, v: VReg) -> Option<Word> {
        let v = self.resolve_copies(v);
        if let Some(&word) = self.words.get(&v) {
            return Some(word);
        }
        let word = self.word_uncached(v)?;
        self.words.insert(v, word);
        Some(word)
    }

    fn word_uncached(&mut self, v: VReg) -> Option<Word> {
        let val = self.value(v)?;
        self.require_range(&val.fits63?, &InvariantRange::Imm63);
        if let Some(raw) = val.raw {
            return Some(Word {
                vec: raw,
                odd: true,
            });
        }
        let vec = match self.defs.get(&v) {
            Some(SsaInst::ConstInt { val, .. }) => self.splat_const(2 * *val),
            Some(SsaInst::BinOp {
                op: op @ (PrimOp::BitAnd | PrimOp::BitOr | PrimOp::BitXor),
                lhs,
                rhs,
                ..
            }) => {
                let l = self.word(*lhs)?;
                let r = self.word(*rhs)?;
                let (kind, odd) = match op {
                    PrimOp::BitAnd => (SimdBinOpKind::BitAnd, l.odd && r.odd),
                    PrimOp::BitOr => (SimdBinOpKind::BitOr, l.odd || r.odd),
                    _ => (SimdBinOpKind::BitXor, l.odd != r.odd),
                };
                let vec = self.body_binop(SimdElem::I64, kind, l.vec, r.vec);
                return Some(Word { vec, odd });
            }
            None if v != self.lp.iv => match self.doubled_splats.get(&val.vec) {
                Some(&doubled) => doubled,
                None => {
                    let doubled = self.fresh_vec();
                    let inst = SsaInst::SimdBinOp {
                        dst: doubled,
                        width: self.width,
                        elem: SimdElem::I64,
                        op: SimdBinOpKind::Add,
                        lhs: val.vec,
                        rhs: val.vec,
                    };
                    if self.hoist {
                        self.pre.push(inst);
                    } else {
                        self.body.push(inst);
                    }
                    self.doubled_splats.insert(val.vec, doubled);
                    doubled
                }
            },
            _ => self.body_binop(SimdElem::I64, SimdBinOpKind::Add, val.vec, val.vec),
        };
        Some(Word { vec, odd: false })
    }

    /// The word of a sum or difference of two values that fit an immediate, and a vector whose
    /// sign bits tell where the result does not: doubled, it overflows 64 bits exactly there.
    fn sum_word(&mut self, v: VReg) -> Option<(Word, VReg)> {
        let Some(SsaInst::BinOp {
            op: op @ (PrimOp::Add | PrimOp::Sub),
            lhs,
            rhs,
            ..
        }) = self.defs.get(&v)
        else {
            return None;
        };
        let (l, mut r) = (self.word(*lhs)?, self.word(*rhs)?);
        if r.odd && (l.odd || *op == PrimOp::Sub) {
            let one = self.splat_const(1);
            r = Word {
                vec: self.body_binop(SimdElem::I64, SimdBinOpKind::BitXor, r.vec, one),
                odd: false,
            };
        }
        let kind = if *op == PrimOp::Add {
            SimdBinOpKind::Add
        } else {
            SimdBinOpKind::Sub
        };
        let vec = self.body_binop(SimdElem::I64, kind, l.vec, r.vec);
        // A sum overflows when both operands differ from it in sign, a difference when its left
        // side differs from both others.
        let other = if *op == PrimOp::Add { vec } else { l.vec };
        let a = self.body_binop(SimdElem::I64, SimdBinOpKind::BitXor, l.vec, vec);
        let b = self.body_binop(SimdElem::I64, SimdBinOpKind::BitXor, r.vec, other);
        let ov = self.body_binop(SimdElem::I64, SimdBinOpKind::BitAnd, a, b);
        let odd = l.odd || r.odd;
        Some((Word { vec, odd }, ov))
    }

    /// Instructions that set `dst` to `iv, iv op 1, ...`.
    fn iv_vector(&mut self, dst: VReg, iv: VReg, op: SimdBinOpKind) -> [SsaInst; 2] {
        let iota = match self.iota {
            Some(v) => v,
            None => {
                let v = self.fresh_vec();
                self.pre.push(SsaInst::SimdIota {
                    dst: v,
                    width: self.width,
                    elem: SimdElem::I64,
                });
                self.iota = Some(v);
                v
            }
        };
        let base = self.fresh_vec();
        [
            SsaInst::SimdSplat {
                dst: base,
                width: self.width,
                elem: SimdElem::I64,
                scalar: iv,
            },
            SsaInst::SimdBinOp {
                dst,
                width: self.width,
                elem: SimdElem::I64,
                op,
                lhs: base,
                rhs: iota,
            },
        ]
    }

    /// Ends an iteration: `stores`, then `iv` moves by `step`.
    fn advance(&mut self, stores: Vec<SsaInst>, iv: VReg, step: i64) -> (Vec<SsaInst>, VReg) {
        let mut insts = stores;
        let step_c = self.fresh(ValType::Scalar);
        insts.push(SsaInst::ConstInt {
            dst: step_c,
            val: step,
        });
        let next = self.fresh(ValType::Scalar);
        insts.push(SsaInst::BinOp {
            dst: next,
            op: match self.lp.dir {
                IvDirection::Up => PrimOp::Add,
                IvDirection::Down => PrimOp::Sub,
            },
            lhs: iv,
            rhs: step_c,
        });
        (insts, next)
    }

    fn emit(&mut self, stores: &[(VReg, VReg, VReg)], copies: i64) -> Option<VectorLoop> {
        let lp = self.lp;
        let lanes = lane_count(self.width, self.elem);
        let step = copies * lanes;
        // Loops over untagged integers alone cost so little that short ones stay scalar.
        let cheap = !self.has_mem && is_untagged(self.func, lp);
        let has_tail = copies > 1 && self.tail;
        let first = if has_tail { lanes } else { step };
        let iv0_arg = lp.entry_args[lp.iv_idx];
        let known_start = self.func.blocks[0].insts.iter().find_map(|i| match i {
            SsaInst::ConstInt { dst, val } if *dst == iv0_arg && (0..1 << 32).contains(val) => {
                Some(*val)
            }
            _ => None,
        });
        // Short loops go straight to the scalar loop: bb0 only counts the iterations.
        let least = if cheap {
            first.max(self.min_cheap)
        } else {
            first
        };

        // Enter only with a full step of iterations left. `last` is the largest (Up) or smallest
        // (Down) induction value that still has one; neither it nor the step can overflow.
        // Boxed integers are left to the guards, which decode what bb0 only untags.
        let quick_iv0 = self.entry_quick_int(iv0_arg);
        let mut quick = quick_iv0 != iv0_arg;
        let enter;
        let iv0;
        let (limit, last) = match lp.dir {
            IvDirection::Up => {
                let limit_arg = match self.defs.get(&lp.limit) {
                    Some(SsaInst::ConstInt { val, .. }) => self.entry_const(*val),
                    Some(_) => return None,
                    None => {
                        let src = self.invariant_source(lp.limit)?;
                        if !is_int(self.func, src) {
                            return None;
                        }
                        src
                    }
                };
                // Constants made above have no type in `func`.
                let is_new = limit_arg >= self.func.num_vregs;
                let quick_limit = if is_new {
                    limit_arg
                } else {
                    self.entry_quick_int(limit_arg)
                };
                quick |= quick_limit != limit_arg;
                enter = match known_start {
                    Some(start) => {
                        let least_c = self.entry_const(start + least);
                        self.entry_binop(PrimOp::Ge, quick_limit, least_c)
                    }
                    None => {
                        let trips = self.entry_binop(PrimOp::Sub, quick_limit, quick_iv0);
                        let least_c = self.entry_const(least);
                        self.entry_binop(PrimOp::Ge, trips, least_c)
                    }
                };
                self.gate = std::mem::take(&mut self.entry);
                iv0 = self.entry_int(iv0_arg);
                let limit = if is_new {
                    limit_arg
                } else {
                    self.entry_int(limit_arg)
                };
                let lanes_c = self.entry_const(first);
                let last = self.entry_binop(PrimOp::Sub, limit, lanes_c);
                if quick || known_start.is_none() {
                    // Then `limit - iv0` did not overflow.
                    self.signs.extend([iv0, limit]);
                }
                if quick {
                    let spare = self.entry_binop(PrimOp::Sub, last, iv0);
                    self.signs.push(spare);
                }
                (limit, last)
            }
            IvDirection::Down => {
                let least_c = self.entry_const(least);
                enter = self.entry_binop(PrimOp::Ge, quick_iv0, least_c);
                self.gate = std::mem::take(&mut self.entry);
                iv0 = self.entry_int(iv0_arg);
                let lanes_c = self.entry_const(first);
                if quick {
                    // Neither value being negative, the difference does not overflow.
                    let spare = self.entry_binop(PrimOp::Sub, iv0, lanes_c);
                    self.signs.extend([iv0, spare]);
                }
                (lanes_c, lanes_c)
            }
        };
        let (vec_step_op, cont_op) = match lp.dir {
            IvDirection::Up => (SimdBinOpKind::Add, PrimOp::Le),
            IvDirection::Down => (SimdBinOpKind::Sub, PrimOp::Ge),
        };

        // The exit precedes the loop so that metering charges every edge out of a vector
        // iteration, not only the ones that repeat it.
        let guards_id = self.func.blocks.len();
        let has_guards = self.has_mem || !self.signs.is_empty();
        let pre_id = guards_id + usize::from(has_guards);
        let exit_id = pre_id + 1;
        let loop_id = pre_id + 2;

        // The main loop.
        let iv = self.fresh(ValType::Scalar);
        let accs: Vec<VReg> = lp.reductions.iter().map(|_| self.fresh_vec()).collect();
        let main = self.iteration(stores, copies, iv, &accs)?;
        let has_checks = main.ok.is_some();
        let mut iv0_args = vec![iv0];
        for (red, &elem) in lp.reductions.iter().zip(&main.acc_elems) {
            let identity = self.fresh(ValType::Scalar);
            self.pre.push(SsaInst::ConstInt {
                dst: identity,
                val: if red.kind == SimdReduceKind::BitAnd {
                    -1
                } else {
                    0
                },
            });
            iv0_args.push(self.push_splat(elem, identity, true));
        }
        let mut mid_args = iv0_args.clone();
        let mut loop_params = vec![iv];
        loop_params.extend(&accs);
        let mut next_extra = Vec::new();
        if let Some(vec_iv) = self.vec_iv {
            let init = self.fresh_vec();
            let insts = self.iv_vector(init, iv0, vec_step_op);
            self.pre.extend(insts);
            iv0_args.push(init);
            loop_params.push(vec_iv);
            let step = self.splat_const(step);
            next_extra.push(self.body_binop(SimdElem::I64, vec_step_op, vec_iv, step));
        }
        let (mut latch, iv_next) = self.advance(main.stores, iv, step);
        let main_last = if !has_tail {
            last
        } else {
            let main_last = self.fresh(ValType::Scalar);
            match lp.dir {
                IvDirection::Up => {
                    let more = self.fresh(ValType::Scalar);
                    self.pre.push(SsaInst::ConstInt {
                        dst: more,
                        val: step - lanes,
                    });
                    self.pre.push(SsaInst::BinOp {
                        dst: main_last,
                        op: PrimOp::Sub,
                        lhs: last,
                        rhs: more,
                    });
                }
                // `last` is the constant `lanes`.
                IvDirection::Down => self.pre.push(SsaInst::ConstInt {
                    dst: main_last,
                    val: step,
                }),
            }
            main_last
        };
        let more = self.fresh(ValType::Scalar);
        latch.push(SsaInst::BinOp {
            dst: more,
            op: cont_op,
            lhs: iv_next,
            rhs: main_last,
        });
        let after_loop = if !has_tail {
            exit_id
        } else {
            loop_id + 1 + usize::from(has_checks)
        };
        let mut done_args = vec![iv_next];
        done_args.extend(&main.acc_next);
        let mut again_args = done_args.clone();
        again_args.extend(next_extra);
        let mut stay_args = vec![iv];
        stay_args.extend(&accs);
        let mut loop_blocks = Vec::new();
        push_iteration(
            &mut loop_blocks,
            loop_id,
            loop_params,
            std::mem::take(&mut self.body),
            main.ok,
            latch,
            SsaTerm::CondBr {
                cond: more,
                then_target: loop_id,
                then_args: again_args,
                else_target: after_loop,
                else_args: done_args,
            },
            (after_loop, stay_args),
        );

        // One more vector when the unrolled loop leaves enough iterations.
        let pre_term = if !has_tail {
            SsaTerm::Br {
                target: loop_id,
                args: iv0_args,
            }
        } else {
            let enter = self.fresh(ValType::Scalar);
            self.pre.push(SsaInst::BinOp {
                dst: enter,
                op: cont_op,
                lhs: iv0,
                rhs: main_last,
            });
            let mid_id = after_loop;
            let tail_id = mid_id + 1;
            let iv = self.fresh(ValType::Scalar);
            let accs: Vec<VReg> = lp.reductions.iter().map(|_| self.fresh_vec()).collect();
            let tail = self.iteration(stores, 1, iv, &accs)?;
            let mut body = std::mem::take(&mut self.body);
            if let Some(vec_iv) = self.vec_iv {
                let insts = self.iv_vector(vec_iv, iv, vec_step_op);
                body.splice(0..0, insts);
            }
            let fits = self.fresh(ValType::Scalar);
            let mut stay_args = vec![iv];
            stay_args.extend(&accs);
            loop_blocks.push(SsaBlock {
                id: mid_id,
                params: stay_args.clone(),
                insts: vec![SsaInst::BinOp {
                    dst: fits,
                    op: cont_op,
                    lhs: iv,
                    rhs: last,
                }],
                term: SsaTerm::CondBr {
                    cond: fits,
                    then_target: tail_id,
                    then_args: Vec::new(),
                    else_target: exit_id,
                    else_args: stay_args.clone(),
                },
            });
            let (latch, iv_next) = self.advance(tail.stores, iv, lanes);
            let mut done_args = vec![iv_next];
            done_args.extend(&tail.acc_next);
            push_iteration(
                &mut loop_blocks,
                tail_id,
                Vec::new(),
                body,
                tail.ok,
                latch,
                SsaTerm::Br {
                    target: exit_id,
                    args: done_args,
                },
                (exit_id, stay_args),
            );
            mid_args.truncate(1 + accs.len());
            SsaTerm::CondBr {
                cond: enter,
                then_target: loop_id,
                then_args: iv0_args,
                else_target: mid_id,
                else_args: mid_args,
            }
        };

        for &arr in &self.arrays.clone() {
            let is_bytes = self.elem == SimdElem::I8;
            let len = self.fresh(ValType::Scalar);
            self.entry.push(SsaInst::UnOp {
                dst: len,
                op: if is_bytes {
                    PrimOp::BytesLen
                } else {
                    PrimOp::ArrayLen
                },
                arg: arr,
            });
            let room = self.entry_binop(PrimOp::Sub, len, limit);
            self.signs.push(room);
        }
        if !self.reads.is_empty() && !self.writes.is_empty() {
            let arrays: Vec<VReg> = self.writes.union(&self.reads).copied().collect();
            let addresses: BTreeMap<VReg, VReg> = arrays
                .into_iter()
                .map(|a| (a, self.entry_quick_int(a)))
                .collect();
            for &w in &self.writes.clone() {
                for &r in &self.reads.clone() {
                    self.guard(PrimOp::Ne, addresses[&w], addresses[&r]);
                }
            }
        }

        // Exit: fold the lanes into the incoming accumulators and finish in the scalar loop.
        let exit_iv = self.fresh(ValType::Scalar);
        let mut exit_params = vec![exit_iv];
        let mut exit_insts = Vec::new();
        let mut scalar_args = lp.entry_args.clone();
        scalar_args[lp.iv_idx] = exit_iv;
        for (red, &elem) in lp.reductions.iter().zip(&main.acc_elems) {
            let vec = self.fresh_vec();
            exit_params.push(vec);
            let reduced = self.fresh(ValType::Scalar);
            exit_insts.push(SsaInst::SimdReduce {
                dst: reduced,
                width: self.width,
                elem,
                op: red.kind,
                vec,
            });
            let merged = self.fresh(ValType::Scalar);
            exit_insts.push(SsaInst::BinOp {
                dst: merged,
                op: red.op,
                lhs: lp.entry_args[red.param_idx],
                rhs: reduced,
            });
            scalar_args[red.param_idx] = merged;
        }

        let signs = std::mem::take(&mut self.signs);
        if let Some((&first, rest)) = signs.split_first() {
            let any = rest
                .iter()
                .fold(first, |acc, &s| self.entry_binop(PrimOp::BitOr, acc, s));
            let zero = self.entry_const(0);
            self.guard(PrimOp::Ge, any, zero);
        }
        let conds = std::mem::take(&mut self.conds);
        let mut pre = std::mem::take(&mut self.pre);
        let mut blocks = Vec::new();
        if has_guards {
            let passed = conds[1..]
                .iter()
                .fold(conds[0], |acc, &c| self.entry_binop(PrimOp::BitAnd, acc, c));
            blocks.push(SsaBlock {
                id: guards_id,
                params: Vec::new(),
                insts: std::mem::take(&mut self.entry),
                term: SsaTerm::CondBr {
                    cond: passed,
                    then_target: pre_id,
                    then_args: Vec::new(),
                    else_target: guards_id,
                    else_args: Vec::new(),
                },
            });
        } else {
            debug_assert!(conds.is_empty());
            pre.splice(0..0, std::mem::take(&mut self.entry));
        }
        blocks.extend([
            SsaBlock {
                id: pre_id,
                params: Vec::new(),
                insts: pre,
                term: pre_term,
            },
            SsaBlock {
                id: exit_id,
                params: exit_params,
                insts: exit_insts,
                term: SsaTerm::Br {
                    target: 1,
                    args: scalar_args,
                },
            },
        ]);
        blocks.extend(loop_blocks);
        // Both checks fail to one block next to the scalar loop, which takes the references.
        let skip_id = guards_id + blocks.len();
        if has_guards && let SsaTerm::CondBr { else_target, .. } = &mut blocks[0].term {
            *else_target = skip_id;
        }
        blocks.push(SsaBlock {
            id: skip_id,
            params: Vec::new(),
            insts: Vec::new(),
            term: SsaTerm::Br {
                target: 1,
                args: lp.entry_args.clone(),
            },
        });
        remove_unused_simd(&mut blocks);

        Some(VectorLoop {
            blocks,
            gate: std::mem::take(&mut self.gate),
            enter,
            num_vregs: self.next_vreg,
            new_types: std::mem::take(&mut self.new_types),
        })
    }

    fn resolve_copies(&self, mut v: VReg) -> VReg {
        while let Some(SsaInst::Copy { src, .. }) = self.defs.get(&v) {
            v = *src;
        }
        v
    }

    fn is_unknown_invariant(&self, v: VReg) -> bool {
        !self.defs.contains_key(&v)
            && self
                .invariant_source(v)
                .is_some_and(|s| type_of(self.func, s) != ValType::Scalar)
    }
}

const fn reduction_op(kind: SimdReduceKind) -> Option<SimdBinOpKind> {
    match kind {
        SimdReduceKind::Add => Some(SimdBinOpKind::Add),
        SimdReduceKind::BitAnd => Some(SimdBinOpKind::BitAnd),
        SimdReduceKind::BitOr => Some(SimdBinOpKind::BitOr),
        SimdReduceKind::BitXor => Some(SimdBinOpKind::BitXor),
        SimdReduceKind::AllOdd | SimdReduceKind::AllNegative => None,
    }
}

/// Appends an iteration as one block, or as two when its elements are checked before the stores:
/// a failed check goes to `on_fail` with nothing written.
#[allow(clippy::too_many_arguments)]
fn push_iteration(
    blocks: &mut Vec<SsaBlock>,
    id: BlockId,
    params: Vec<VReg>,
    mut insts: Vec<SsaInst>,
    ok: Option<VReg>,
    latch: Vec<SsaInst>,
    term: SsaTerm,
    on_fail: (BlockId, Vec<VReg>),
) {
    let Some(ok) = ok else {
        insts.extend(latch);
        blocks.push(SsaBlock {
            id,
            params,
            insts,
            term,
        });
        return;
    };
    blocks.push(SsaBlock {
        id,
        params,
        insts,
        term: SsaTerm::CondBr {
            cond: ok,
            then_target: id + 1,
            then_args: Vec::new(),
            else_target: on_fail.0,
            else_args: on_fail.1,
        },
    });
    blocks.push(SsaBlock {
        id: id + 1,
        params: Vec::new(),
        insts: latch,
        term,
    });
}

/// Drops vector values nothing reads, such as the decoded form of an element that is only copied.
fn remove_unused_simd(blocks: &mut [SsaBlock]) {
    loop {
        let mut used: BTreeSet<VReg> = blocks.iter().flat_map(|b| term_inputs(&b.term)).collect();
        for inst in blocks.iter().flat_map(|b| &b.insts) {
            for_each_inst_input(inst, |v| {
                used.insert(v);
            });
        }
        let mut removed = false;
        for bb in blocks.iter_mut() {
            bb.insts.retain(|inst| {
                let dead = matches!(
                    inst,
                    SsaInst::SimdBinOp { dst, .. }
                        | SsaInst::SimdSplat { dst, .. }
                        | SsaInst::SimdIota { dst, .. }
                        | SsaInst::ConstInt { dst, .. } if !used.contains(dst)
                );
                removed |= dead;
                !dead
            });
        }
        if !removed {
            return;
        }
    }
}

impl VectorLoop {
    fn install(self, func: &SsaFunc) -> SsaFunc {
        let mut out = func.clone();
        out.vreg_types.truncate(func.num_vregs);
        out.vreg_types.extend(self.new_types);
        out.num_vregs = self.num_vregs;
        out.blocks[0].insts.extend(self.gate);
        out.blocks[0].term = SsaTerm::CondBr {
            cond: self.enter,
            then_target: func.blocks.len(),
            then_args: Vec::new(),
            else_target: func.blocks.len() + self.blocks.len() - 1,
            else_args: Vec::new(),
        };
        out.blocks.extend(self.blocks);
        out
    }
}

/// Moves the blocks in `range`, the last of `func`, to directly after block 0.
fn move_blocks_behind_entry(func: &mut SsaFunc, range: std::ops::Range<BlockId>) {
    debug_assert_eq!(range.end, func.blocks.len());
    let order: Vec<BlockId> = std::iter::once(0)
        .chain(range.clone())
        .chain(1..range.start)
        .collect();
    reorder_blocks(func, &order);
}

/// Puts the blocks of `func` in `order` and numbers them by it.
fn reorder_blocks(func: &mut SsaFunc, order: &[BlockId]) {
    debug_assert_eq!(order.len(), func.blocks.len());
    let mut place = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        place[old] = new;
    }
    func.blocks.sort_by_key(|bb| place[bb.id]);
    for (id, bb) in func.blocks.iter_mut().enumerate() {
        bb.id = id;
        match &mut bb.term {
            SsaTerm::Br { target, .. } => *target = place[*target],
            SsaTerm::CondBr {
                then_target,
                else_target,
                ..
            } => {
                *then_target = place[*then_target];
                *else_target = place[*else_target];
            }
            _ => {}
        }
    }
}

fn is_simd(func: &SsaFunc, v: VReg) -> bool {
    matches!(type_of(func, v), ValType::Simd128 | ValType::Simd256)
}

/// Assigns each SIMD vreg of `func` a register in `0..regs` such that two vregs that are live at
/// the same time never share one. Returns `None` when `regs` registers are not enough.
#[must_use]
pub fn assign_simd_regs(func: &SsaFunc, regs: usize) -> Option<BTreeMap<VReg, u8>> {
    let simd = |v: &VReg| is_simd(func, *v);
    if !func
        .vreg_types
        .iter()
        .any(|t| matches!(t, ValType::Simd128 | ValType::Simd256))
    {
        return Some(BTreeMap::new());
    }
    let edges = |bb: &SsaBlock| -> Vec<(BlockId, Vec<VReg>)> {
        match &bb.term {
            SsaTerm::Br { target, args } => vec![(*target, args.clone())],
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => vec![
                (*then_target, then_args.clone()),
                (*else_target, else_args.clone()),
            ],
            _ => Vec::new(),
        }
    };

    let nb = func.blocks.len();
    let mut live_in: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); nb];
    let live_out = |live_in: &[BTreeSet<VReg>], bb: &SsaBlock| -> BTreeSet<VReg> {
        edges(bb)
            .into_iter()
            .flat_map(|(t, args)| {
                live_in[t]
                    .iter()
                    .copied()
                    .chain(args.into_iter().filter(simd))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    loop {
        let mut changed = false;
        for (bi, bb) in func.blocks.iter().enumerate().rev() {
            let mut live = live_out(&live_in, bb);
            for inst in bb.insts.iter().rev() {
                if let Some(d) = inst_dst(inst) {
                    live.remove(&d);
                }
                for_each_inst_input(inst, |u| {
                    if simd(&u) {
                        live.insert(u);
                    }
                });
            }
            for p in &bb.params {
                live.remove(p);
            }
            if live != live_in[bi] {
                live_in[bi] = live;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut order: Vec<VReg> = Vec::new();
    let mut conflicts: BTreeMap<VReg, BTreeSet<VReg>> = BTreeMap::new();
    let mut hints: BTreeMap<VReg, BTreeSet<VReg>> = BTreeMap::new();
    let mut conflict = |a: VReg, b: VReg| {
        if a != b {
            conflicts.entry(a).or_default().insert(b);
            conflicts.entry(b).or_default().insert(a);
        }
    };
    for bb in &func.blocks {
        let mut live = live_out(&live_in, bb);
        for (target, args) in edges(bb) {
            for (&p, a) in func.blocks[target].params.iter().zip(args) {
                if simd(&p) {
                    hints.entry(p).or_default().insert(a);
                    hints.entry(a).or_default().insert(p);
                }
            }
        }
        for inst in bb.insts.iter().rev() {
            if let Some(d) = inst_dst(inst).filter(simd) {
                live.remove(&d);
                for &l in &live {
                    conflict(d, l);
                }
            }
            for_each_inst_input(inst, |u| {
                if simd(&u) {
                    live.insert(u);
                }
            });
        }
        let params: Vec<VReg> = bb.params.iter().copied().filter(simd).collect();
        for (i, &p) in params.iter().enumerate() {
            for &q in live.iter().chain(&params[i + 1..]) {
                conflict(p, q);
            }
        }
        order.extend(params);
        order.extend(bb.insts.iter().filter_map(inst_dst).filter(simd));
    }

    let mut regs_of: BTreeMap<VReg, u8> = BTreeMap::new();
    for v in order {
        let taken: BTreeSet<u8> = conflicts
            .get(&v)
            .into_iter()
            .flatten()
            .filter_map(|c| regs_of.get(c).copied())
            .collect();
        let hinted = hints
            .get(&v)
            .into_iter()
            .flatten()
            .filter_map(|h| regs_of.get(h).copied())
            .find(|r| !taken.contains(r));
        let reg = match hinted {
            Some(r) => r,
            None => (0..u8::try_from(regs).ok()?).find(|r| !taken.contains(r))?,
        };
        regs_of.insert(v, reg);
    }
    Some(regs_of)
}

/// Orders the simultaneous register moves `(dst, src)` of a branch, breaking cycles with
/// `scratch`.
#[must_use]
pub fn plan_simd_moves(moves: &[(u8, u8)], scratch: u8) -> Vec<(u8, u8)> {
    let mut pending: Vec<(u8, u8)> = moves.iter().copied().filter(|(d, s)| d != s).collect();
    let mut out = Vec::new();
    while !pending.is_empty() {
        let ready = pending
            .iter()
            .position(|(d, _)| pending.iter().all(|(_, s)| s != d));
        if let Some(i) = ready {
            out.push(pending.swap_remove(i));
        } else {
            let (_, src) = pending[0];
            out.push((scratch, src));
            for (_, s) in &mut pending {
                if *s == src {
                    *s = scratch;
                }
            }
        }
    }
    out
}
