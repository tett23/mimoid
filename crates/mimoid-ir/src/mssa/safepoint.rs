//! Safepoint placement and verification for Haskell preemptive scheduling and async exceptions
//! (root ADR 0250).

use super::llir::{SsaFunc, SsaInst, SsaProgram, SsaTerm};
use super::{BlockId, VReg, tarjan_sccs};
use crate::builtins::ValType;
use crate::mcore::{CoreExpr, CoreProgram};
use crate::sym::SymTable;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Returns the names of functions in `core` that receive a safepoint under root ADR 0250:
/// - functions containing a loop (`While`, recursive `Join` jump, or self tail call),
/// - functions in a direct/tail call cycle, or
/// - closure/thunk/CAF bodies that can reach an unknown closure call or `Force` via direct calls.
#[must_use]
pub fn core_safepoint_funcs(core: &CoreProgram) -> BTreeSet<String> {
    if core.funcs.is_empty() {
        return BTreeSet::new();
    }
    let name_to_idx: BTreeMap<&str, usize> = core
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let n = core.funcs.len();
    let mut direct_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut has_loop = vec![false; n];
    let mut reaches_unknown_or_force = vec![false; n];
    let mut indirect_bodies = vec![false; n];

    for caf in &core.cafs {
        if let Some(&idx) = name_to_idx.get(caf.func.as_str()) {
            indirect_bodies[idx] = true;
        }
    }

    for (idx, f) in core.funcs.iter().enumerate() {
        let mut refs = BTreeSet::new();
        let mut joins = BTreeSet::new();
        scan_core_expr(
            &f.body,
            &core.syms,
            &f.name,
            f.params.len(),
            &name_to_idx,
            &mut refs,
            &mut joins,
            &mut has_loop[idx],
            &mut reaches_unknown_or_force[idx],
            &mut indirect_bodies,
        );
        direct_adj[idx] = refs.into_iter().collect();
    }

    let mut result = BTreeSet::new();

    // 1. Direct/tail call cycles.
    let sccs = tarjan_sccs(&direct_adj);
    for scc in sccs {
        let is_cycle = scc.len() > 1 || (scc.len() == 1 && direct_adj[scc[0]].contains(&scc[0]));
        if is_cycle {
            for idx in scc {
                result.insert(core.funcs[idx].name.clone());
            }
        }
    }

    // 2. Functions containing loops.
    for (idx, &flag) in has_loop.iter().enumerate() {
        if flag {
            result.insert(core.funcs[idx].name.clone());
        }
    }

    // 3. Closure/thunk/CAF bodies that can reach unknown closure calls or `Force` via direct calls.
    let mut rev_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (caller, callees) in direct_adj.iter().enumerate() {
        for &callee in callees {
            rev_adj[callee].push(caller);
        }
    }
    let mut queue = VecDeque::new();
    for (idx, &flag) in reaches_unknown_or_force.iter().enumerate() {
        if flag {
            queue.push_back(idx);
        }
    }
    while let Some(idx) = queue.pop_front() {
        for &caller in &rev_adj[idx] {
            if !reaches_unknown_or_force[caller] {
                reaches_unknown_or_force[caller] = true;
                queue.push_back(caller);
            }
        }
    }
    for idx in 0..n {
        if indirect_bodies[idx] && reaches_unknown_or_force[idx] {
            result.insert(core.funcs[idx].name.clone());
        }
    }

    result
}

#[allow(clippy::too_many_arguments)]
fn scan_core_expr<'a>(
    expr: &'a CoreExpr,
    syms: &'a SymTable,
    cur_func: &str,
    cur_arity: usize,
    name_to_idx: &BTreeMap<&str, usize>,
    direct_refs: &mut BTreeSet<usize>,
    active_joins: &mut BTreeSet<&'a str>,
    has_loop: &mut bool,
    has_unknown_or_force: &mut bool,
    indirect_bodies: &mut [bool],
) {
    match expr {
        CoreExpr::While { cond, body } => {
            *has_loop = true;
            scan_core_expr(
                cond,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            scan_core_expr(
                body,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let name = syms.resolve(*func);
            if *is_tail && name == cur_func && args.len() == cur_arity {
                *has_loop = true;
            }
            if let Some(&idx) = name_to_idx.get(name) {
                direct_refs.insert(idx);
            }
            for a in args {
                scan_core_expr(
                    a,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            *has_unknown_or_force = true;
            scan_core_expr(
                closure,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            for a in args {
                scan_core_expr(
                    a,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
        }
        CoreExpr::Force(inner) => {
            *has_unknown_or_force = true;
            scan_core_expr(
                inner,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Closure { func, captures } => {
            let name = syms.resolve(*func);
            if let Some(&idx) = name_to_idx.get(name) {
                indirect_bodies[idx] = true;
            }
            for c in captures {
                scan_core_expr(
                    c,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
        }
        CoreExpr::LetThunk { value, body, .. } => {
            // Thunk body is lifted into its own function and can be forced indirectly.
            *has_unknown_or_force = true;
            scan_core_expr(
                value,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            scan_core_expr(
                body,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Let { value, body, .. } => {
            scan_core_expr(
                value,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            scan_core_expr(
                body,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                scan_core_expr(
                    &b.value,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
            scan_core_expr(
                body,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Join {
            name, body, cont, ..
        } => {
            let jname = syms.resolve(*name);
            let inserted = active_joins.insert(jname);
            scan_core_expr(
                body,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            if inserted {
                active_joins.remove(jname);
            }
            scan_core_expr(
                cont,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Jump { name, args } => {
            let jname = syms.resolve(*name);
            if active_joins.contains(jname) {
                *has_loop = true;
            }
            for a in args {
                scan_core_expr(
                    a,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            scan_core_expr(
                cond,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            scan_core_expr(
                then_br,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            scan_core_expr(
                else_br,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            scan_core_expr(
                scrutinee,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            for alt in alts {
                scan_core_expr(
                    &alt.body,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
            if let Some(d) = default {
                scan_core_expr(
                    d,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            scan_core_expr(
                body,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
            scan_core_expr(
                handler,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Throw(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            scan_core_expr(
                e,
                syms,
                cur_func,
                cur_arity,
                name_to_idx,
                direct_refs,
                active_joins,
                has_loop,
                has_unknown_or_force,
                indirect_bodies,
            );
        }
        CoreExpr::Perform { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. } => {
            for a in args {
                scan_core_expr(
                    a,
                    syms,
                    cur_func,
                    cur_arity,
                    name_to_idx,
                    direct_refs,
                    active_joins,
                    has_loop,
                    has_unknown_or_force,
                    indirect_bodies,
                );
            }
        }
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::FloatLit(_)
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => {}
        CoreExpr::Handle { .. }
        | CoreExpr::RecordMake { .. }
        | CoreExpr::RecordGet { .. }
        | CoreExpr::RecordSet { .. } => {
            *has_unknown_or_force = true;
        }
    }
}

/// Computes the set of mSSA function indices that are recursive under root ADR 0250:
/// - in a direct/tail call cycle, or
/// - a closure/thunk/`ThunkYield` continuation body that can reach an unknown closure call,
///   `Force`, or `ThunkYield` via direct/tail calls.
fn ssa_recursive_funcs(program: &SsaProgram) -> Vec<bool> {
    let n = program.funcs.len();
    let name_to_idx: BTreeMap<&str, usize> = program
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indirect_body = vec![false; n];
    let mut reaches_indirect = vec![false; n];

    for caf in &program.cafs {
        let entry = super::caf_entry_name(&caf.func);
        if let Some(&idx) = name_to_idx.get(entry.as_str()) {
            indirect_body[idx] = true;
        }
    }

    for (idx, f) in program.funcs.iter().enumerate() {
        let mut callees = BTreeSet::new();
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Call { func, .. } => {
                        if let Some(&t) = name_to_idx.get(func.as_str()) {
                            callees.insert(t);
                        }
                    }
                    SsaInst::MakeClosure { func, .. }
                    | SsaInst::MakeBounceClosure { func, .. }
                    | SsaInst::AllocThunk { func, .. } => {
                        if let Some(&t) = name_to_idx.get(func.as_str()) {
                            indirect_body[t] = true;
                        }
                    }
                    SsaInst::ThunkYield { cont_func, .. } => {
                        reaches_indirect[idx] = true;
                        if let Some(&t) = name_to_idx.get(cont_func.as_str()) {
                            indirect_body[t] = true;
                        }
                    }
                    SsaInst::ApplyClosure { .. }
                    | SsaInst::ApplyClosureStep { .. }
                    | SsaInst::ApplyBounce { .. }
                    | SsaInst::Force { .. } => {
                        reaches_indirect[idx] = true;
                    }
                    _ => {}
                }
            }
            match &bb.term {
                SsaTerm::TailCall { func, .. } => {
                    if let Some(&t) = name_to_idx.get(func.as_str()) {
                        callees.insert(t);
                    }
                }
                SsaTerm::TailApplyClosure { .. } => {
                    reaches_indirect[idx] = true;
                }
                _ => {}
            }
        }
        adj[idx] = callees.into_iter().collect();
    }

    let mut is_rec = vec![false; n];
    for scc in tarjan_sccs(&adj) {
        if scc.len() > 1 || (scc.len() == 1 && adj[scc[0]].contains(&scc[0])) {
            for idx in scc {
                is_rec[idx] = true;
            }
        }
    }

    let mut rev_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (caller, callees) in adj.iter().enumerate() {
        for &callee in callees {
            rev_adj[callee].push(caller);
        }
    }
    let mut queue = VecDeque::new();
    for (idx, &flag) in reaches_indirect.iter().enumerate() {
        if flag {
            queue.push_back(idx);
        }
    }
    while let Some(idx) = queue.pop_front() {
        for &caller in &rev_adj[idx] {
            if !reaches_indirect[caller] {
                reaches_indirect[caller] = true;
                queue.push_back(caller);
            }
        }
    }
    for idx in 0..n {
        if indirect_body[idx] && reaches_indirect[idx] {
            is_rec[idx] = true;
        }
    }
    is_rec
}

/// Inserts `SsaInst::Safepoint` + `ExcCheck` + unwind branch at every loop backedge and at the
/// entry of every recursive function (root ADR 0250). Must run before ownership/RC insertion so
/// Perceus inserts drops along the unwind edges.
pub fn insert_safepoints(program: &mut SsaProgram) {
    let is_rec = ssa_recursive_funcs(program);
    for (idx, func) in program.funcs.iter_mut().enumerate() {
        insert_func_safepoints(func, is_rec[idx]);
    }
}

fn fresh_vreg(func: &mut SsaFunc, ty: ValType) -> VReg {
    let v = func.num_vregs;
    func.num_vregs += 1;
    if func.vreg_types.len() < func.num_vregs {
        func.vreg_types.resize(func.num_vregs, ValType::Unknown);
    }
    func.vreg_types[v] = ty;
    v
}

fn append_unwind_placeholder(func: &mut SsaFunc) -> BlockId {
    let (zero_ty, inst_kind) = if func.ret_type == ValType::Float64 {
        (ValType::Float64, 0u8)
    } else if super::boxing::is_raw_val_type(func.ret_type) {
        (ValType::Scalar, 1u8)
    } else {
        (ValType::TaggedImm63, 2u8)
    };
    let zero = fresh_vreg(func, zero_ty);
    let inst = match inst_kind {
        0 => SsaInst::ConstFloat { dst: zero, bits: 0 },
        1 => SsaInst::ConstInt { dst: zero, val: 0 },
        _ => SsaInst::ConstTaggedInt {
            dst: zero,
            raw_bits: 1,
        },
    };
    let exc_bb = func.blocks.len();
    func.blocks.push(super::llir::SsaBlock {
        id: exc_bb,
        params: Vec::new(),
        insts: vec![inst],
        term: SsaTerm::Return { val: zero },
    });
    exc_bb
}

/// Computes block dominators for reachable blocks in `func`.
fn compute_dominators(func: &SsaFunc) -> Vec<Option<BTreeSet<BlockId>>> {
    let n = func.blocks.len();
    let mut preds: Vec<Vec<BlockId>> = vec![Vec::new(); n];
    for (b_idx, bb) in func.blocks.iter().enumerate() {
        match &bb.term {
            SsaTerm::Br { target, .. } => {
                if *target < n {
                    preds[*target].push(b_idx);
                }
            }
            SsaTerm::CondBr {
                then_target,
                else_target,
                ..
            } => {
                if *then_target < n {
                    preds[*then_target].push(b_idx);
                }
                if *else_target < n && *else_target != *then_target {
                    preds[*else_target].push(b_idx);
                }
            }
            SsaTerm::Return { .. }
            | SsaTerm::TailCall { .. }
            | SsaTerm::TailApplyClosure { .. }
            | SsaTerm::RuntimeFail { .. }
            | SsaTerm::Trap => {}
        }
    }

    let mut reachable = vec![false; n];
    let mut q = VecDeque::new();
    if n > 0 {
        reachable[0] = true;
        q.push_back(0);
    }
    while let Some(b) = q.pop_front() {
        let succs: Vec<BlockId> = match &func.blocks[b].term {
            SsaTerm::Br { target, .. } => vec![*target],
            SsaTerm::CondBr {
                then_target,
                else_target,
                ..
            } => vec![*then_target, *else_target],
            SsaTerm::Return { .. }
            | SsaTerm::TailCall { .. }
            | SsaTerm::TailApplyClosure { .. }
            | SsaTerm::RuntimeFail { .. }
            | SsaTerm::Trap => Vec::new(),
        };
        for s in succs {
            if s < n && !reachable[s] {
                reachable[s] = true;
                q.push_back(s);
            }
        }
    }

    let all_reach: BTreeSet<BlockId> = (0..n).filter(|&i| reachable[i]).collect();
    let mut dom: Vec<Option<BTreeSet<BlockId>>> = vec![None; n];
    if n == 0 {
        return dom;
    }
    let mut entry = BTreeSet::new();
    entry.insert(0);
    dom[0] = Some(entry);
    for (i, d) in dom.iter_mut().enumerate().skip(1) {
        if reachable[i] {
            *d = Some(all_reach.clone());
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for b in 1..n {
            if !reachable[b] {
                continue;
            }
            let mut iter = preds[b]
                .iter()
                .copied()
                .filter(|&p| reachable[p])
                .filter_map(|p| dom[p].as_ref());
            let Some(first) = iter.next() else {
                continue;
            };
            let mut next = first.clone();
            for p_dom in iter {
                next.retain(|x| p_dom.contains(x));
            }
            next.insert(b);
            if dom[b].as_ref() != Some(&next) {
                dom[b] = Some(next);
                changed = true;
            }
        }
    }
    dom
}

fn insert_safepoint_edge(func: &mut SsaFunc, target: BlockId, args: Vec<VReg>) -> BlockId {
    let flag = fresh_vreg(func, ValType::Scalar);
    let exc_bb = append_unwind_placeholder(func);
    let ok_bb = func.blocks.len();
    func.blocks.push(super::llir::SsaBlock {
        id: ok_bb,
        params: Vec::new(),
        insts: Vec::new(),
        term: SsaTerm::Br { target, args },
    });
    let sp_bb = func.blocks.len();
    func.blocks.push(super::llir::SsaBlock {
        id: sp_bb,
        params: Vec::new(),
        insts: vec![SsaInst::Safepoint, SsaInst::ExcCheck { dst: flag }],
        term: SsaTerm::CondBr {
            cond: flag,
            then_target: exc_bb,
            then_args: Vec::new(),
            else_target: ok_bb,
            else_args: Vec::new(),
        },
    });
    sp_bb
}

fn insert_func_safepoints(func: &mut SsaFunc, is_recursive: bool) {
    if func.blocks.is_empty() {
        return;
    }

    // 1. Split every loop backedge (where target dominates source) with a safepoint block.
    let dom = compute_dominators(func);
    let orig_len = func.blocks.len();
    let is_backedge = |src: BlockId, dst: BlockId| -> bool {
        dom.get(src)
            .and_then(|d| d.as_ref())
            .is_some_and(|set| set.contains(&dst))
    };

    for bb_idx in 0..orig_len {
        let term = func.blocks[bb_idx].term.clone();
        match term {
            SsaTerm::Br { target, args } if is_backedge(bb_idx, target) => {
                let sp_bb = insert_safepoint_edge(func, target, args);
                func.blocks[bb_idx].term = SsaTerm::Br {
                    target: sp_bb,
                    args: Vec::new(),
                };
            }
            SsaTerm::CondBr {
                cond,
                then_target,
                then_args,
                else_target,
                else_args,
            } => {
                let t_back = is_backedge(bb_idx, then_target);
                let e_back = is_backedge(bb_idx, else_target);
                if t_back || e_back {
                    let new_then = if t_back {
                        insert_safepoint_edge(func, then_target, then_args)
                    } else {
                        then_target
                    };
                    let new_then_args = if t_back {
                        Vec::new()
                    } else {
                        func.blocks[bb_idx].term.clone_then_args()
                    };
                    let new_else = if e_back {
                        insert_safepoint_edge(func, else_target, else_args)
                    } else {
                        else_target
                    };
                    let new_else_args = if e_back {
                        Vec::new()
                    } else {
                        func.blocks[bb_idx].term.clone_else_args()
                    };
                    func.blocks[bb_idx].term = SsaTerm::CondBr {
                        cond,
                        then_target: new_then,
                        then_args: new_then_args,
                        else_target: new_else,
                        else_args: new_else_args,
                    };
                }
            }
            _ => {}
        }
    }

    // 2. Recursive function entry safepoint.
    if is_recursive {
        let old_insts = std::mem::take(&mut func.blocks[0].insts);
        let old_term = std::mem::replace(
            &mut func.blocks[0].term,
            SsaTerm::Br {
                target: 0,
                args: Vec::new(),
            },
        );
        let flag = fresh_vreg(func, ValType::Scalar);
        let exc_bb = append_unwind_placeholder(func);
        let body_bb = func.blocks.len();
        func.blocks.push(super::llir::SsaBlock {
            id: body_bb,
            params: Vec::new(),
            insts: old_insts,
            term: old_term,
        });
        func.blocks[0].insts = vec![SsaInst::Safepoint, SsaInst::ExcCheck { dst: flag }];
        func.blocks[0].term = SsaTerm::CondBr {
            cond: flag,
            then_target: exc_bb,
            then_args: Vec::new(),
            else_target: body_bb,
            else_args: Vec::new(),
        };
    }
}

trait CondBrArgs {
    fn clone_then_args(&self) -> Vec<VReg>;
    fn clone_else_args(&self) -> Vec<VReg>;
}

impl CondBrArgs for SsaTerm {
    fn clone_then_args(&self) -> Vec<VReg> {
        match self {
            SsaTerm::CondBr { then_args, .. } => then_args.clone(),
            _ => Vec::new(),
        }
    }

    fn clone_else_args(&self) -> Vec<VReg> {
        match self {
            SsaTerm::CondBr { else_args, .. } => else_args.clone(),
            _ => Vec::new(),
        }
    }
}

/// Checks ADR 0250's mSSA safepoint invariants:
/// - every direct/tail call cycle passes through at least one `SsaInst::Safepoint`, and
/// - every `SsaInst::Safepoint` is followed by `SsaInst::ExcCheck`.
pub fn verify_safepoints(program: &SsaProgram) -> Result<(), String> {
    let n = program.funcs.len();
    let name_to_idx: BTreeMap<&str, usize> = program
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut has_sp = vec![false; n];

    for (idx, f) in program.funcs.iter().enumerate() {
        let mut callees = BTreeSet::new();
        for bb in &f.blocks {
            for (i, inst) in bb.insts.iter().enumerate() {
                if matches!(inst, SsaInst::Safepoint) {
                    has_sp[idx] = true;
                    let next_is_exc = bb
                        .insts
                        .get(i + 1)
                        .is_some_and(|n_inst| matches!(n_inst, SsaInst::ExcCheck { .. }));
                    if !next_is_exc {
                        return Err(format!(
                            "{}: bb{} Safepoint is not followed by ExcCheck",
                            f.name, bb.id
                        ));
                    }
                }
                if let SsaInst::Call { func, .. } = inst
                    && let Some(&t) = name_to_idx.get(func.as_str())
                {
                    callees.insert(t);
                }
            }
            if let SsaTerm::TailCall { func, .. } = &bb.term
                && let Some(&t) = name_to_idx.get(func.as_str())
            {
                callees.insert(t);
            }
        }
        adj[idx] = callees.into_iter().collect();
    }

    for scc in tarjan_sccs(&adj) {
        let is_cycle = scc.len() > 1 || (scc.len() == 1 && adj[scc[0]].contains(&scc[0]));
        if is_cycle && !scc.iter().any(|&idx| has_sp[idx]) {
            let names: Vec<&str> = scc
                .iter()
                .map(|&i| program.funcs[i].name.as_str())
                .collect();
            return Err(format!(
                "call cycle without Safepoint: {}",
                names.join(", ")
            ));
        }
    }
    Ok(())
}
