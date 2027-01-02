mod analysis;
mod effect_keys;
mod effect_thunk_cells;
mod effect_thunk_outside;
mod effect_thunk_resumes;
mod effect_thunks;
mod effects;
mod inline;
mod ir;
mod prune;
mod purity;
mod raw_ints;
mod records;
mod simplify;
mod tailrec;
mod thunk;

pub use analysis::{collect_free_vars, collect_free_vars_and_calls};
pub use effects::{TAG_EFF_RAW_CTX, TAG_EVIDENCE_VEC, program_has_effects};
pub use inline::{InlineBudget, inline_small_funcs, inline_small_funcs_with_budget};
pub use ir::{
    CafDecl, ConstraintPred, CoreAlt, CoreExpr, CoreFunc, CoreHandler, CoreHostEffect, CoreProgram,
    CoreRecBinding, CycleMode, HandlerKind, InlineHint, IntKind, LowerError, OptimizationStats,
    OriginId, PrimOp, Purity, RuntimeOrigin, fmt_core_expr,
};
pub(crate) use ir::{expr_result_val_type, variable_for_operand};
pub use prune::{collect_reachable_ctors, is_internal_ctor_name};
pub(crate) use purity::infer_expr_purity_with_syms;
pub use purity::{classify_handler_body, infer_expr_purity};
pub(crate) use simplify::map_expr_children;
pub use simplify::rewrite_bottom_up;
pub use thunk::{
    Demand, break_cyclic_closure_letrecs, has_cyclic_closure_letrec, sink_conditional_thunks,
    strictify_thunks,
};

use analysis::*;
use effect_keys::*;
use effect_thunk_cells::{add_suspend_helpers, no_tokens};
use effect_thunks::{
    Build, EffectThunks, Release, cell_of_value, has_raw_kont, lower_effect_thunks,
};
use effects::*;
use inline::*;
use prune::*;
use purity::*;
use raw_ints::*;
use records::*;
use simplify::*;
use tailrec::*;
use thunk::*;

use crate::builtins::{CtorInfo, ValType};
use crate::profiler::{PassTimingUs, measure_slot_us};
use crate::sym::{BitSet, RefSymTable, SymId, SymIdMap, SymMap, SymTable};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

pub fn optimize_core_program(
    program: CoreProgram,
    optimize: bool,
) -> (CoreProgram, OptimizationStats) {
    optimize_core_program_profiled(program, optimize, None)
}

/// Optimizes a `CoreProgram`, optionally recording per-subpass timings when `timings` is `Some`.
pub fn optimize_core_program_profiled(
    mut program: CoreProgram,
    optimize: bool,
    mut timings: Option<&mut PassTimingUs>,
) -> (CoreProgram, OptimizationStats) {
    lower_witnesses(&mut program);
    let mut fresh = 0usize;
    let mut stats = OptimizationStats::default();
    if optimize {
        run_phase1_passes(&mut program, &mut fresh, &mut stats, timings.as_deref_mut());
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.prune_unreachable_funcs_us),
            || prune_unreachable_funcs(&mut program),
        );
    } else {
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.lower_algebraic_effects_us),
            || lower_algebraic_effects(&mut program, &mut fresh, &mut stats),
        );
        // A front end can leave a function that nothing calls and that resumes outside a handler.
        if program.funcs.iter().any(|f| count_resumes(&f.body) > 0) {
            prune_unreachable_funcs(&mut program);
        }
    }
    lower_records(&mut program, &mut fresh);
    break_cyclic_closure_letrecs(&mut program);
    mark_tail_positions(&mut program);
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.rewrite_non_tail_recursion_us),
        || rewrite_non_tail_recursion(&mut program, &mut fresh, &mut stats),
    );
    if optimize {
        measure_slot_us(timings.map(|t| &mut t.prune_unreachable_funcs_us), || {
            prune_unreachable_funcs(&mut program)
        });
    }
    (program, stats)
}

fn collect_func_arities(program: &CoreProgram) -> SymMap<usize> {
    let mut map = SymMap::with_capacity(program.funcs.len());
    for f in &program.funcs {
        map.insert(&f.name, f.params.len());
    }
    map
}

fn run_phase1_passes(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
    mut timings: Option<&mut PassTimingUs>,
) {
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.specialize_typeclasses_us),
        || specialize_typeclasses(program, stats),
    );
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.lower_algebraic_effects_us),
        || lower_algebraic_effects(program, fresh, stats),
    );

    measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.thunk_transforms_us),
        || {
            for func in &mut program.funcs {
                func.body = sink_conditional_thunks(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    stats,
                );
            }
            let strict_params = compute_strict_params(program);
            let raw_funcs = raw_int_funcs(program);
            let syms = &program.syms;
            for func in &mut program.funcs {
                let raw = RawInts::of_func(func, syms, &program.ctors, &raw_funcs);
                func.body = strictify_thunks_with_demand(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    syms,
                    &strict_params,
                    &raw,
                    stats,
                );
            }
        },
    );

    let func_arities = collect_func_arities(program);
    let raw_funcs = raw_int_funcs(program);
    let mut erased_map: BTreeMap<SymId, BTreeSet<usize>> = BTreeMap::new();
    let mut erased_by_name: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for func in &mut program.funcs {
        let raw = RawInts::of_func(func, &program.syms, &program.ctors, &raw_funcs);
        let mut ctx = SimplifyCtx::new(&mut program.syms, fresh, stats).with_raw(raw);
        let mut scope = SimplifyScope::new(&func.params, &func_arities, ctx.vars);
        measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.simplify_core_us),
            || {
                func.body = simplify_core(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &mut scope,
                    &mut ctx,
                );
            },
        );
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.erase_dependent_args_us),
            || {
                erase_unused_dependent_params(func, ctx.vars, ctx.stats);
                if !func.erased_params.is_empty() {
                    let fid = ctx.vars.intern(&func.name);
                    erased_map.insert(fid, func.erased_params.clone());
                    erased_by_name.insert(func.name.clone(), func.erased_params.clone());
                }
            },
        );
        func.purity = infer_expr_purity(&func.body);
    }
    if !erased_map.is_empty() {
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.erase_dependent_args_us),
            || {
                let mut orig_sigs: BTreeMap<SymId, (Vec<String>, Vec<ValType>, ValType)> =
                    BTreeMap::new();
                for f in &program.funcs {
                    if let Some(erased_id) = program.syms.get(&f.name)
                        && erased_map.contains_key(&erased_id)
                    {
                        orig_sigs.insert(
                            erased_id,
                            (f.params.clone(), f.param_types.clone(), f.ret_type),
                        );
                    }
                }
                let mut closure_wrappers: Vec<CoreFunc> = Vec::new();
                let syms = &mut program.syms;
                for func in &mut program.funcs {
                    if let Some(erased) = erased_by_name.get(&func.name) {
                        let mut new_params = Vec::new();
                        let mut new_param_types = Vec::new();
                        let mut old_to_new: Vec<Option<usize>> =
                            Vec::with_capacity(func.params.len());
                        for (i, p) in func.params.iter().enumerate() {
                            if !erased.contains(&i) {
                                old_to_new.push(Some(new_params.len()));
                                new_params.push(p.clone());
                                new_param_types.push(
                                    func.param_types.get(i).copied().unwrap_or(ValType::Unknown),
                                );
                            } else {
                                old_to_new.push(None);
                            }
                        }
                        func.params = new_params;
                        func.param_types = new_param_types;
                        func.unique_params = func
                            .unique_params
                            .iter()
                            .filter_map(|&idx| old_to_new.get(idx).and_then(|m| *m))
                            .collect();
                        func.erased_params.clear();
                    }
                    func.body = strip_erased_call_args(
                        std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                        syms,
                        &erased_map,
                        &orig_sigs,
                        fresh,
                        &mut closure_wrappers,
                    );
                }
                program.funcs.extend(closure_wrappers);
                program.rebuild_func_index();
            },
        );
    }

    measure_slot_us(timings.map(|t| &mut t.simplify_core_us), || {
        let initial_total_nodes: usize =
            program.funcs.iter().map(|f| expr_node_count(&f.body)).sum();
        let mut remaining_growth = (initial_total_nodes / 2).max(4096);
        for _ in 0..4 {
            let mut budget = InlineBudget::for_total_nodes(initial_total_nodes);
            budget.max_program_growth_nodes = remaining_growth;
            let (inlined, grown) = inline_small_funcs_budget_tracked(program, fresh, stats, budget);
            remaining_growth = remaining_growth.saturating_sub(grown);
            let func_arities = collect_func_arities(program);
            let raw_funcs = raw_int_funcs(program);
            let mut simplified = false;
            for func in &mut program.funcs {
                let raw = RawInts::of_func(func, &program.syms, &program.ctors, &raw_funcs);
                let mut ctx = SimplifyCtx::new(&mut program.syms, fresh, stats).with_raw(raw);
                let mut scope = SimplifyScope::new(&func.params, &func_arities, ctx.vars);
                func.body = simplify_core(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &mut scope,
                    &mut ctx,
                );
                if ctx.changed {
                    simplified = true;
                }
                func.purity = infer_expr_purity(&func.body);
            }
            if !inlined && !simplified {
                break;
            }
        }

        // Re-run conditional thunk sinking and demand-based strictification after inlining,
        // followed by a final simplify_core pass to fold newly exposed Force/dead bindings.
        for func in &mut program.funcs {
            func.body = sink_conditional_thunks(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                stats,
            );
        }
        let strict_params = compute_strict_params(program);
        let raw_funcs = raw_int_funcs(program);
        for func in &mut program.funcs {
            let raw = RawInts::of_func(func, &program.syms, &program.ctors, &raw_funcs);
            func.body = strictify_thunks_with_demand(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &program.syms,
                &strict_params,
                &raw,
                stats,
            );
        }
        let func_arities = collect_func_arities(program);
        for func in &mut program.funcs {
            let raw = RawInts::of_func(func, &program.syms, &program.ctors, &raw_funcs);
            let mut ctx = SimplifyCtx::new(&mut program.syms, fresh, stats).with_raw(raw);
            let mut scope = SimplifyScope::new(&func.params, &func_arities, ctx.vars);
            func.body = simplify_core(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &mut scope,
                &mut ctx,
            );
            func.purity = infer_expr_purity(&func.body);
        }

        propagate_interprocedural_purity(program);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_func(name: &str, params: Vec<&str>, body: CoreExpr) -> CoreFunc {
        let param_types = vec![ValType::Unknown; params.len()];
        CoreFunc {
            name: name.to_owned(),
            is_pub: true,
            params: params.into_iter().map(str::to_owned).collect(),
            param_types,
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body,
        }
    }

    fn intern_program_funcs(program: &CoreProgram) -> SymTable {
        let mut fn_syms = SymTable::with_capacity(program.funcs.len());
        for f in &program.funcs {
            fn_syms.intern(&f.name);
        }
        fn_syms
    }

    fn compute_fn_closure_targets_exhaustive_ref(
        program: &CoreProgram,
        fn_syms: &SymTable,
    ) -> Vec<BitSet> {
        let n = fn_syms.len();
        let mut env_closures = vec![BitSet::with_bits(n); n];
        let mut flow_closures = vec![BitSet::with_bits(n); n];
        let mut ret_closures = vec![BitSet::with_bits(n); n];
        let mut fn_calls: Vec<Vec<ClosureCallEdge>> = vec![Vec::new(); n];

        for f in &program.funcs {
            let fid = fn_syms.get(&f.name).expect("interned").as_usize();
            let mut var_clo = BTreeMap::new();
            let mut non_callee_vars = BTreeSet::new();
            let mut bare_escaping = BTreeSet::new();
            let mut all_local = BTreeSet::new();
            collect_local_closure_flow(
                &f.body,
                &mut var_clo,
                &mut non_callee_vars,
                &mut bare_escaping,
                &mut all_local,
            );
            let mut escaping = bare_escaping;
            for (v, t) in var_clo {
                if non_callee_vars.contains(&v) {
                    escaping.insert(t);
                }
            }
            for t in &all_local {
                if let Some(tid) = fn_syms.get(program.syms.resolve(*t)) {
                    env_closures[fid].insert(tid.as_usize());
                }
            }
            for t in &escaping {
                if let Some(tid) = fn_syms.get(program.syms.resolve(*t)) {
                    flow_closures[fid].insert(tid.as_usize());
                    ret_closures[fid].insert(tid.as_usize());
                }
            }

            let mut edges = Vec::new();
            collect_call_edges_for_closures(&f.body, &program.syms, fn_syms, &mut edges);
            fn_calls[fid] = edges;
        }
        let transfers: Vec<(usize, ClosureTransfers)> = program
            .funcs
            .iter()
            .map(|f| {
                let fid = fn_syms.get(&f.name).expect("interned").as_usize();
                (fid, ClosureTransfers::of(&f.body, &program.syms, fn_syms))
            })
            .collect();
        let mut channels: BTreeMap<ClosureChannel, BitSet> = BTreeMap::new();

        let mut tmp_set = BitSet::with_bits(n);
        loop {
            let mut changed = false;
            for f in &program.funcs {
                let fid = fn_syms.get(&f.name).expect("interned").as_usize();
                let caller_flow_nonempty = !flow_closures[fid].is_empty();
                for edge in &fn_calls[fid] {
                    let cid = edge.cid;
                    for &tid in &edge.direct_clos {
                        changed |= env_closures[cid].insert(tid);
                        changed |= flow_closures[cid].insert(tid);
                    }
                    if edge.has_opaque_arg && caller_flow_nonempty {
                        tmp_set.clear();
                        tmp_set.union_with(&flow_closures[fid]);
                        changed |= env_closures[cid].union_with(&tmp_set);
                        changed |= flow_closures[cid].union_with(&tmp_set);
                    }
                    if !ret_closures[cid].is_empty() {
                        tmp_set.clear();
                        tmp_set.union_with(&ret_closures[cid]);
                        changed |= env_closures[fid].union_with(&tmp_set);
                        changed |= flow_closures[fid].union_with(&tmp_set);
                        if !is_scalar_non_closure_expr(&f.body) {
                            changed |= ret_closures[fid].union_with(&tmp_set);
                        }
                    }
                }
                if !env_closures[fid].is_empty() {
                    let mut t_ret_union = BitSet::with_bits(n);
                    for tid in env_closures[fid].iter() {
                        if !ret_closures[tid].is_empty() {
                            t_ret_union.union_with(&ret_closures[tid]);
                        }
                    }
                    if !t_ret_union.is_empty() {
                        changed |= env_closures[fid].union_with(&t_ret_union);
                        changed |= flow_closures[fid].union_with(&t_ret_union);
                    }
                }
            }
            for (fid, t) in &transfers {
                let can_return = program
                    .funcs
                    .iter()
                    .find(|f| fn_syms.get(&f.name).is_some_and(|i| i.as_usize() == *fid))
                    .is_some_and(|f| !is_scalar_non_closure_expr(&f.body));
                for (c, args) in &t.sends {
                    let sent = args.closures(&flow_closures[*fid]);
                    changed |= channels.entry(c.clone()).or_default().union_with(&sent);
                }
                for c in &t.receives {
                    if let Some(sent) = channels.get(c) {
                        changed |= env_closures[*fid].union_with(sent);
                        changed |= flow_closures[*fid].union_with(sent);
                        if can_return {
                            changed |= ret_closures[*fid].union_with(sent);
                        }
                    }
                }
                let passed = t.call_args.closures(&flow_closures[*fid]);
                for tid in env_closures[*fid].clone().iter() {
                    changed |= env_closures[tid].union_with(&passed);
                    changed |= flow_closures[tid].union_with(&passed);
                }
            }
            if !changed {
                break;
            }
        }

        env_closures
    }

    #[test]
    fn adr0111_i1_worklist_matches_exhaustive_closure_targets() {
        // Case 1: Single function creating and invoking a local closure.
        let mut s = SymTable::new();
        let (x, c, n, clo_leaf) = (
            s.intern("x"),
            s.intern("c"),
            s.intern("n"),
            s.intern("clo_leaf"),
        );
        let single_fn_program = CoreProgram::from_parts(
            s,
            vec![
                make_test_func("clo_leaf", vec!["x"], CoreExpr::Var(x)),
                make_test_func(
                    "single",
                    vec!["n"],
                    CoreExpr::Let {
                        name: c,
                        value: Box::new(CoreExpr::Closure {
                            func: clo_leaf,
                            captures: vec![CoreExpr::Var(n)],
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::CallClosure {
                            closure: Box::new(CoreExpr::Var(c)),
                            args: vec![CoreExpr::IntLit(1)],
                            is_tail: true,
                        }),
                    },
                ),
            ],
            BTreeMap::new(),
            Vec::new(),
        );

        // Case 2: Mutual recursion A -> B -> C with direct closure args, opaque args,
        // higher-order closure returns, and delayed ret_dependents back-propagation.
        let mut s = SymTable::new();
        let (z, x, p, u, arg, r, local_k, tmp) = (
            s.intern("z"),
            s.intern("x"),
            s.intern("p"),
            s.intern("u"),
            s.intern("arg"),
            s.intern("r"),
            s.intern("local_k"),
            s.intern("tmp"),
        );
        let (ret_factory, k_inner, k_outer, fn_a, fn_b, fn_c, k_leaf_arg, k_from_c) = (
            s.intern("ret_factory"),
            s.intern("k_inner"),
            s.intern("k_outer"),
            s.intern("fn_a"),
            s.intern("fn_b"),
            s.intern("fn_c"),
            s.intern("k_leaf_arg"),
            s.intern("k_from_c"),
        );
        let cb = s.intern("cb");
        let v = s.intern("v");
        let complex_program = CoreProgram::from_parts(
            s,
            vec![
                make_test_func("k_inner", vec!["z"], CoreExpr::Var(z)),
                make_test_func(
                    "k_outer",
                    vec!["x"],
                    CoreExpr::App {
                        func: ret_factory,
                        args: vec![CoreExpr::Var(x)],
                        is_tail: true,
                    },
                ),
                make_test_func(
                    "ret_factory",
                    vec!["x"],
                    CoreExpr::Closure {
                        func: k_inner,
                        captures: vec![CoreExpr::Var(x)],
                    },
                ),
                make_test_func(
                    "fn_a",
                    vec!["p"],
                    CoreExpr::Let {
                        name: local_k,
                        value: Box::new(CoreExpr::Closure {
                            func: k_outer,
                            captures: vec![],
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::Let {
                            name: tmp,
                            value: Box::new(CoreExpr::CallClosure {
                                closure: Box::new(CoreExpr::Var(local_k)),
                                args: vec![CoreExpr::Var(p)],
                                is_tail: false,
                            }),
                            purity: Purity::TotalPure,
                            body: Box::new(CoreExpr::App {
                                func: fn_b,
                                args: vec![
                                    CoreExpr::Closure {
                                        func: k_leaf_arg,
                                        captures: vec![],
                                    },
                                    CoreExpr::Var(tmp),
                                ],
                                is_tail: true,
                            }),
                        }),
                    },
                ),
                make_test_func(
                    "fn_b",
                    vec!["cb", "arg"],
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::BoolLit(true)),
                        then_br: Box::new(CoreExpr::App {
                            func: fn_c,
                            args: vec![CoreExpr::Var(cb)],
                            is_tail: false,
                        }),
                        else_br: Box::new(CoreExpr::Var(arg)),
                    },
                ),
                make_test_func(
                    "fn_c",
                    vec!["x"],
                    CoreExpr::Let {
                        name: r,
                        value: Box::new(CoreExpr::App {
                            func: fn_a,
                            args: vec![CoreExpr::Var(x)],
                            is_tail: false,
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::If {
                            cond: Box::new(CoreExpr::BoolLit(false)),
                            then_br: Box::new(CoreExpr::Var(r)),
                            else_br: Box::new(CoreExpr::Closure {
                                func: k_from_c,
                                captures: vec![],
                            }),
                        }),
                    },
                ),
                make_test_func("scalar_caller", vec!["v"], CoreExpr::IntLit(42)),
                make_test_func(
                    "scalar_with_call",
                    vec!["v"],
                    CoreExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            CoreExpr::App {
                                func: ret_factory,
                                args: vec![CoreExpr::Var(v)],
                                is_tail: false,
                            },
                            CoreExpr::IntLit(1),
                        ],
                    },
                ),
                make_test_func("k_leaf_arg", vec!["u"], CoreExpr::Var(u)),
                make_test_func("k_from_c", vec!["u"], CoreExpr::Var(u)),
            ],
            BTreeMap::new(),
            Vec::new(),
        );

        // Case 3: Self-recursive function with opaque argument and closure return.
        let mut s = SymTable::new();
        let (x, n, f, k_self, rec_fn) = (
            s.intern("x"),
            s.intern("n"),
            s.intern("f"),
            s.intern("k_self"),
            s.intern("rec_fn"),
        );
        let self_rec_program = CoreProgram::from_parts(
            s,
            vec![
                make_test_func("k_self", vec!["x"], CoreExpr::Var(x)),
                make_test_func(
                    "rec_fn",
                    vec!["n", "f"],
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::Prim {
                            op: PrimOp::Eq,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(n), CoreExpr::IntLit(0)],
                        }),
                        then_br: Box::new(CoreExpr::Closure {
                            func: k_self,
                            captures: vec![],
                        }),
                        else_br: Box::new(CoreExpr::App {
                            func: rec_fn,
                            args: vec![
                                CoreExpr::Prim {
                                    op: PrimOp::Sub,
                                    kind: IntKind::Unresolved,
                                    args: vec![CoreExpr::Var(n), CoreExpr::IntLit(1)],
                                },
                                CoreExpr::Var(f),
                            ],
                            is_tail: true,
                        }),
                    },
                ),
            ],
            BTreeMap::new(),
            Vec::new(),
        );

        for (label, program) in [
            ("single_fn", single_fn_program),
            ("complex_mutual_rec", complex_program),
            ("self_rec", self_rec_program),
        ] {
            let fn_syms = intern_program_funcs(&program);
            let actual = compute_fn_closure_targets(&program, &fn_syms);
            let expected = compute_fn_closure_targets_exhaustive_ref(&program, &fn_syms);
            assert_eq!(
                actual, expected,
                "closure targets mismatch for case {label}"
            );
        }

        // Case 4: Deterministic pseudo-random synthetic CorePrograms covering cycles,
        // direct/opaque args, escaping vs non-escaping closures, and scalar bodies.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next_u64 = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for trial in 0..32 {
            let num_funcs = 6 + (next_u64() % 10) as usize;
            let mut s = SymTable::new();
            let s_x = s.intern("x");
            let s_lc = s.intern("lc");
            let g_syms: Vec<SymId> = (0..num_funcs)
                .map(|i| s.intern_owned(format!("g_{i}")))
                .collect();
            let mut funcs = Vec::with_capacity(num_funcs);
            for i in 0..num_funcs {
                let mut expr = match next_u64() % 4 {
                    0 => CoreExpr::IntLit(i as i64),
                    1 => CoreExpr::Closure {
                        func: g_syms[next_u64() as usize % num_funcs],
                        captures: vec![CoreExpr::Var(s_x)],
                    },
                    2 => CoreExpr::Var(s_x),
                    _ => CoreExpr::Let {
                        name: s_lc,
                        value: Box::new(CoreExpr::Closure {
                            func: g_syms[next_u64() as usize % num_funcs],
                            captures: vec![],
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::CallClosure {
                            closure: Box::new(CoreExpr::Var(s_lc)),
                            args: vec![CoreExpr::IntLit(0)],
                            is_tail: false,
                        }),
                    },
                };
                let num_calls = (next_u64() % 4) as usize;
                for c in 0..num_calls {
                    let callee = g_syms[next_u64() as usize % num_funcs];
                    let arg = match next_u64() % 3 {
                        0 => CoreExpr::IntLit(1),
                        1 => CoreExpr::Closure {
                            func: g_syms[next_u64() as usize % num_funcs],
                            captures: vec![],
                        },
                        _ => CoreExpr::Var(s_x),
                    };
                    let call_expr = CoreExpr::App {
                        func: callee,
                        args: vec![arg],
                        is_tail: false,
                    };
                    let r_name = s.intern_owned(format!("r_{c}"));
                    expr = CoreExpr::Let {
                        name: r_name,
                        value: Box::new(call_expr),
                        purity: Purity::TotalPure,
                        body: Box::new(expr),
                    };
                }
                if next_u64() % 5 == 0 {
                    expr = CoreExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![expr, CoreExpr::IntLit(1)],
                    };
                }
                funcs.push(make_test_func(&format!("g_{i}"), vec!["x"], expr));
            }
            let program = CoreProgram::from_parts(s, funcs, BTreeMap::new(), Vec::new());
            let fn_syms = intern_program_funcs(&program);
            let actual = compute_fn_closure_targets(&program, &fn_syms);
            let expected = compute_fn_closure_targets_exhaustive_ref(&program, &fn_syms);
            assert_eq!(
                actual, expected,
                "closure targets mismatch on synthetic trial {trial}"
            );
        }
    }

    #[test]
    fn adr0111_i2_empty_and_large_sparse_programs_terminate_quickly() {
        // Empty program (0 functions).
        let empty_program = CoreProgram::new();
        let empty_syms = intern_program_funcs(&empty_program);
        let (empty_actual, empty_pops, empty_merges) =
            compute_fn_closure_targets_with_metrics(&empty_program, &empty_syms);
        assert!(empty_actual.is_empty());
        assert_eq!(empty_pops, 0);
        assert_eq!(empty_merges, 0);

        // Program with calls but no closures (all ret_closures empty).
        let mut s = SymTable::new();
        let no_closure_funcs = (0..64)
            .map(|i| {
                let body = if i + 1 < 64 {
                    CoreExpr::App {
                        func: s.intern_owned(format!("f_{}", i + 1)),
                        args: vec![CoreExpr::IntLit(i as i64)],
                        is_tail: true,
                    }
                } else {
                    CoreExpr::IntLit(0)
                };
                make_test_func(&format!("f_{i}"), vec!["x"], body)
            })
            .collect();
        let no_closure_program =
            CoreProgram::from_parts(s, no_closure_funcs, BTreeMap::new(), Vec::new());
        let no_clo_syms = intern_program_funcs(&no_closure_program);
        let (no_clo_actual, no_clo_pops, no_clo_merges) =
            compute_fn_closure_targets_with_metrics(&no_closure_program, &no_clo_syms);
        let no_clo_expected =
            compute_fn_closure_targets_exhaustive_ref(&no_closure_program, &no_clo_syms);
        assert_eq!(no_clo_actual, no_clo_expected);
        assert!(no_clo_actual.iter().all(|bs| bs.is_empty()));
        assert!(no_clo_pops <= no_closure_program.funcs.len());
        assert_eq!(no_clo_merges, 0);

        // Large sparse program (>= 1,200 functions, few closure/effect functions).
        let mut s = SymTable::new();
        let mut sparse_funcs = Vec::with_capacity(1205);
        for i in 0..1200 {
            let body = if i % 10 == 0 && i + 1 < 1200 {
                CoreExpr::App {
                    func: s.intern_owned(format!("plain_{}", i + 1)),
                    args: vec![CoreExpr::IntLit(i as i64)],
                    is_tail: true,
                }
            } else {
                CoreExpr::IntLit(i as i64)
            };
            sparse_funcs.push(make_test_func(&format!("plain_{i}"), vec!["x"], body));
        }
        let s_x = s.intern("x");
        let s_state = s.intern("State");
        let s_get = s.intern("get");
        let s_eff_clo = s.intern("eff_clo");
        let s_eff_maker = s.intern("eff_maker");
        let s_eff_mid = s.intern("eff_mid");
        sparse_funcs.push(make_test_func(
            "eff_clo",
            vec!["x"],
            CoreExpr::Perform {
                eff: Some(s_state),
                op: s_get,
                effect_key: None,
                args: vec![CoreExpr::Var(s_x)],
            },
        ));
        sparse_funcs.push(make_test_func(
            "eff_maker",
            vec!["x"],
            CoreExpr::Closure {
                func: s_eff_clo,
                captures: vec![CoreExpr::Var(s_x)],
            },
        ));
        sparse_funcs.push(make_test_func(
            "eff_mid",
            vec!["x"],
            CoreExpr::App {
                func: s_eff_maker,
                args: vec![CoreExpr::Var(s_x)],
                is_tail: false,
            },
        ));
        sparse_funcs.push(make_test_func(
            "eff_top",
            vec!["x"],
            CoreExpr::App {
                func: s_eff_mid,
                args: vec![CoreExpr::Var(s_x)],
                is_tail: true,
            },
        ));

        let sparse_program = CoreProgram::from_parts(s, sparse_funcs, BTreeMap::new(), Vec::new());
        let sparse_syms = intern_program_funcs(&sparse_program);
        let (sparse_actual, sparse_pops, _sparse_merges) =
            compute_fn_closure_targets_with_metrics(&sparse_program, &sparse_syms);
        let sparse_expected =
            compute_fn_closure_targets_exhaustive_ref(&sparse_program, &sparse_syms);
        assert_eq!(sparse_actual, sparse_expected);
        // Only the 120 plain callers + 4 effect functions should ever enter the worklist.
        assert!(
            sparse_pops <= 200,
            "expected sparse worklist pops <= 200, got {sparse_pops}"
        );
    }

    #[test]
    fn adr0124_mcore_inline_hint_and_closure_saturation() {
        let mut s = SymTable::new();
        let s_x = s.intern("x");
        let s_a = s.intern("a");
        let s_big_always = s.intern("big_always");
        let s_small_never = s.intern("small_never");

        // Build a > 32 node function with InlineHint::Always
        let mut big_body = CoreExpr::Var(s_x);
        for i in 1..=20 {
            big_body = CoreExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![big_body, CoreExpr::IntLit(i)],
            };
        }
        assert!(expr_node_count(&big_body) > 32);

        let mut big_fn = make_test_func("big_always", vec!["x", "y"], big_body);
        big_fn.inline_hint = InlineHint::Always;

        let mut never_fn = make_test_func("small_never", vec!["x"], CoreExpr::Var(s_x));
        never_fn.inline_hint = InlineHint::Never;

        let caller = make_test_func(
            "caller",
            vec!["a"],
            CoreExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Closure {
                            func: s_big_always,
                            captures: vec![CoreExpr::Var(s_a)],
                        }),
                        args: vec![CoreExpr::IntLit(1)],
                        is_tail: false,
                    },
                    CoreExpr::App {
                        func: s_small_never,
                        args: vec![CoreExpr::Var(s_a)],
                        is_tail: false,
                    },
                ],
            },
        );

        let mut prog = CoreProgram::from_parts(
            s,
            vec![big_fn, never_fn, caller],
            BTreeMap::new(),
            Vec::new(),
        );
        let mut fresh = 0usize;
        let mut stats = OptimizationStats::default();
        assert!(inline_small_funcs(&mut prog, &mut fresh, &mut stats));
        assert_eq!(stats.inlined_calls, 1);

        let caller_body = &prog.funcs[2].body;
        assert!(!occurs_in_expr(s_big_always, caller_body));
        assert!(matches!(
            caller_body,
            CoreExpr::Prim { args, .. }
                if matches!(&args[1], CoreExpr::App { func, .. } if *func == s_small_never)
        ));
    }

    #[test]
    fn adr0148_i2_simplify_ctx_changed_matches_structural_diff() {
        let mut syms = SymTable::new();
        let s_x = syms.intern("x");
        let s_dead = syms.intern("dead");
        let func_arities = SymMap::new();
        let params = vec!["x".to_owned()];

        let unchanged = CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::Var(s_x), CoreExpr::IntLit(1)],
        };
        let mut fresh = 0usize;
        let mut stats = OptimizationStats::default();
        let mut ctx = SimplifyCtx::new(&mut syms, &mut fresh, &mut stats);
        let mut scope = SimplifyScope::new(&params, &func_arities, ctx.vars);
        let out = simplify_core(unchanged.clone(), &mut scope, &mut ctx);
        assert_eq!(out, unchanged);
        assert!(
            !ctx.changed,
            "unchanged expr must keep ctx.changed == false"
        );

        let with_dead_thunk = CoreExpr::LetThunk {
            name: s_dead,
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::IntLit(99)),
            body: Box::new(unchanged.clone()),
        };
        let mut ctx2 = SimplifyCtx::new(&mut syms, &mut fresh, &mut stats);
        let mut scope2 = SimplifyScope::new(&params, &func_arities, ctx2.vars);
        let out2 = simplify_core(with_dead_thunk.clone(), &mut scope2, &mut ctx2);
        assert_ne!(out2, with_dead_thunk);
        assert_eq!(out2, unchanged);
        assert!(ctx2.changed, "dead LetThunk removal must set ctx.changed");

        let with_force_prim = CoreExpr::Force(Box::new(unchanged.clone()));
        let mut ctx3 = SimplifyCtx::new(&mut syms, &mut fresh, &mut stats);
        let mut scope3 = SimplifyScope::new(&params, &func_arities, ctx3.vars);
        let out3 = simplify_core(with_force_prim.clone(), &mut scope3, &mut ctx3);
        assert_ne!(out3, with_force_prim);
        assert!(ctx3.changed, "Force(Prim) fold must set ctx.changed");
    }

    #[test]
    fn adr0148_i4_unforce_var_all_shadow_constructs() {
        let mut syms = SymTable::new();
        let s_x = syms.intern("x");
        let s_j = syms.intern("j");
        let s_c = syms.intern("C");
        let s_f = syms.intern("f");
        let fx = || CoreExpr::Force(Box::new(CoreExpr::Var(s_x)));
        // Let
        let e_let = CoreExpr::Let {
            name: s_x,
            value: Box::new(fx()),
            body: Box::new(fx()),
            purity: Purity::TotalPure,
        };
        let r_let = unforce_var(s_x, e_let);
        assert!(matches!(
            r_let,
            CoreExpr::Let { value, body, .. }
                if *value == CoreExpr::Var(s_x) && *body == fx()
        ));
        // LetRec
        let e_rec = CoreExpr::LetRec {
            bindings: vec![CoreRecBinding {
                name: s_x,
                cycle_mode: CycleMode::Blackhole,
                value: fx(),
            }],
            body: Box::new(fx()),
        };
        let r_rec = unforce_var(s_x, e_rec);
        assert!(matches!(
            r_rec,
            CoreExpr::LetRec { bindings, body }
                if bindings[0].value == fx() && *body == fx()
        ));
        // Join
        let e_join = CoreExpr::Join {
            name: s_j,
            params: vec![s_x],
            body: Box::new(fx()),
            cont: Box::new(fx()),
        };
        let r_join = unforce_var(s_x, e_join);
        assert!(matches!(
            r_join,
            CoreExpr::Join { body, cont, .. }
                if *body == fx() && *cont == CoreExpr::Var(s_x)
        ));
        // Case
        let e_case = CoreExpr::Case {
            scrutinee: Box::new(fx()),
            alts: vec![CoreAlt {
                tag: 0,
                ctor_name: s_c,
                bindings: vec![s_x],
                body: fx(),
            }],
            default: Some(Box::new(fx())),
        };
        let r_case = unforce_var(s_x, e_case);
        assert!(matches!(
            r_case,
            CoreExpr::Case { scrutinee, alts, default }
                if *scrutinee == CoreExpr::Var(s_x)
                    && alts[0].body == fx()
                    && default.as_deref() == Some(&CoreExpr::Var(s_x))
        ));
        // Closure captures are outer-scope references and MUST be rewritten.
        let e_clo = CoreExpr::Closure {
            func: s_f,
            captures: vec![fx()],
        };
        let r_clo = unforce_var(s_x, e_clo);
        assert!(matches!(
            r_clo,
            CoreExpr::Closure { captures, .. } if captures[0] == CoreExpr::Var(s_x)
        ));
    }
}
