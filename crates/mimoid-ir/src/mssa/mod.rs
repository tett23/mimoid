mod analysis;
mod boxing;
mod cfg;
mod closure_flow;
mod dce;
mod escape;
mod exact;
mod hlir;
mod llir;
mod locals;
mod lower;
mod ownership;
mod rc;
mod rc_check;
mod rc_immediate;
mod safepoint;
mod simd;
mod thunk_split;
mod trampoline;
mod types;
mod uniqueness;

pub use analysis::{CfgAnalysis, compute_liveness_bitsets, const_int_regs, tarjan_sccs};
pub use boxing::{
    insert_uniform_boxing, insert_uniform_boxing_with_layouts, verify_uniform_representation,
};
pub use cfg::{
    compact_cfg, cse_ssa, dce_ssa, licm_ssa, reassociate_int_ops, results_of_unwound_calls,
};
pub use closure_flow::{ClosureCycles, bounce_slot_bytes};
pub use escape::analyze_local_allocs;
pub use hlir::{
    HlirBlock, HlirFunc, HlirInst, HlirProgram, HlirTypeAnalysis, is_hlir_inst,
    verify_hlir_boundary,
};
pub use llir::{
    ConcurrencyMode, LlirBlock, LlirFunc, LlirInst, LlirProgram, OwnershipSummary, ReuseSiteInfo,
    RuntimeFailure, SimdBinOpKind, SimdElem, SimdReduceKind, SimdWidth, SsaBlock, SsaFunc, SsaInst,
    SsaProgram, SsaTerm, max_block_arg_count, simd_block_lane_cost,
};
pub use locals::{share_locals, undefined_reads};
pub use lower::{ExceptionAnalysis, analyze_exceptions, analyze_exceptions_with_safepoints};
pub use ownership::analyze_ownership_and_borrowing;
use ownership::separate_closure_entries;
pub use rc_check::{
    RcBalance, check_rc_balance, check_rc_balance_without_immediates, check_reuse_windows,
};
pub use rc_immediate::elide_immediate_rc;
pub use safepoint::{core_safepoint_funcs, insert_safepoints, verify_safepoints};
pub use simd::vectorize_loops_ssa;
pub use trampoline::lower_trampolines;
pub use types::{
    ClosedCtorFieldKind, CtorFieldLayoutMap, analyze_closed_ctor_fields, infer_vreg_types,
    infer_vreg_types_with_analysis,
};
pub use uniqueness::{analyze_uniqueness_and_branchless_reuse, plan_reuse_and_uniqueness};

use analysis::*;
use boxing::*;
use cfg::*;
use closure_flow::*;
use lower::*;
use rc::*;
use thunk_split::*;
use trampoline::*;
use types::*;

use crate::TailCallMode;
use crate::TargetTriple;
use crate::builtins::{CtorInfo, REINTERPRET_BUILTIN, ValType};
use crate::mcore::{
    CoreExpr, CoreFunc, CoreHostEffect, CoreProgram, IntKind, LowerError, OptimizationStats,
    PrimOp, Purity,
};
use crate::profiler::{PassTimingUs, measure_slot_us};
use crate::sym::{BitSet, SymTable};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub type BlockId = usize;
pub type VReg = usize;

pub const TAG_TRAMP_DONE: u32 = 0x5452_444E;
pub const TAG_TRAMP_MORE: u32 = 0x5452_4D52;
pub const TAG_HOST_OPAQUE: u32 = 0x484F_5051; // "HOPQ"
pub const TAG_BIGINT: u32 = 0x4249_4E54; // "BINT"
pub const TAG_BOXED_I64: u32 = 0x4249_3634; // "BI64"
pub const TAG_BOXED_F64: u32 = 0x4246_3634; // "BF64"
pub const TAG_THUNK: u32 = 0x5448_4E4B; // "THNK"
pub const TAG_MUTREF: u32 = 0x4D52_4546; // "MREF"
pub const TAG_MUTARRAY: u32 = 0x4D41_5252; // "MARR"
pub const TAG_BYTEARRAY: u32 = 0x4241_5252; // "BARR"
pub const THUNK_STATE_UNFORCED: u32 = 0;
pub const THUNK_STATE_EVALUATING: u32 = 1;
pub const THUNK_STATE_BLACKHOLE: u32 = THUNK_STATE_EVALUATING;
pub const THUNK_STATE_EVALUATED: u32 = 2;
/// Name prefix of the thunk entry `__mimoid_caf_{func}` evaluated through a CAF cell (ADR 0162).
pub const CAF_ENTRY_PREFIX: &str = "__mimoid_caf_";
/// Size in bytes of one CAF cell (ADR 0162).
pub const CAF_CELL_BYTES: usize = 32;

/// Returns the CAF entry function name for `func` (ADR 0162).
#[must_use]
pub fn caf_entry_name(func: &str) -> String {
    format!("{CAF_ENTRY_PREFIX}{func}")
}

/// Builds the thunk entry `__mimoid_caf_{func}` for each declared CAF whose function
/// survived optimization with no parameters (ADR 0162).
fn build_caf_entries(core: &CoreProgram) -> Vec<(crate::mcore::CafDecl, CoreFunc)> {
    core.cafs
        .iter()
        .filter_map(|caf| {
            let f = core.funcs.iter().find(|f| f.name == caf.func)?;
            if !f.params.is_empty() {
                return None;
            }
            let func_id = core.syms.get(&caf.func)?;
            let entry = CoreFunc {
                name: caf_entry_name(&caf.func),
                is_pub: false,
                params: vec!["__thunk_self".to_owned()],
                param_types: vec![ValType::HeapPtr],
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: crate::frontend_ir::InlineHint::Never,
                purity: f.purity,
                body: CoreExpr::App {
                    func: func_id,
                    args: Vec::new(),
                    is_tail: false,
                },
            };
            Some((caf.clone(), entry))
        })
        .collect()
}

pub fn lower_to_ssa(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
) -> Result<SsaProgram, LowerError> {
    lower_to_ssa_profiled(core, optimize, stats, None)
}

/// Lowers a `CoreProgram` to `SsaProgram`, optionally recording per-subpass timings when `timings` is `Some`.
pub fn lower_to_ssa_profiled(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    timings: Option<&mut PassTimingUs>,
) -> Result<SsaProgram, LowerError> {
    lower_to_ssa_profiled_with_worklist(core, optimize, stats, timings, false)
}

pub(crate) fn lower_to_ssa_profiled_with_worklist(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    timings: Option<&mut PassTimingUs>,
    worklist_dce: bool,
) -> Result<SsaProgram, LowerError> {
    lower_to_ssa_profiled_with_worklist_and_simd(core, optimize, stats, timings, worklist_dce, None)
}

pub fn lower_to_ssa_profiled_with_worklist_and_simd(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    timings: Option<&mut PassTimingUs>,
    worklist_dce: bool,
    simd_width: Option<SimdWidth>,
) -> Result<SsaProgram, LowerError> {
    let options = LowerToSsaOptions {
        worklist_dce,
        simd_width,
        count_cycles: false,
        continues_after_failure: false,
        safepoints: false,
    };
    lower_to_ssa_with_options(core, optimize, stats, timings, options)
}

/// Settings of [`lower_to_ssa_with_options`].
#[derive(Debug, Clone, Copy, Default)]
pub struct LowerToSsaOptions {
    pub worklist_dce: bool,
    pub simd_width: Option<SimdWidth>,
    /// Counts the cells of recursive bindings, for outputs whose runtime reclaims cycles
    /// (ADR 0209, `CompileOptions::reclaims_cycles`). They are immortal otherwise.
    pub count_cycles: bool,
    /// Whether the output goes on after a runtime failure
    /// ([`crate::CompileOptions::continues_after_failure`]). The exact-integer library then
    /// looks for a failure after every step (root ADR 0185).
    pub continues_after_failure: bool,
    /// Inserts `SsaInst::Safepoint` at loop backedges and recursive function entries and marks
    /// safepoint functions and non-WHNF forces as may-throw (root ADR 0250).
    pub safepoints: bool,
}

pub fn lower_to_ssa_with_options(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    mut timings: Option<&mut PassTimingUs>,
    options: LowerToSsaOptions,
) -> Result<SsaProgram, LowerError> {
    let LowerToSsaOptions {
        worklist_dce,
        simd_width,
        count_cycles,
        continues_after_failure,
        safepoints,
    } = options;
    let owned_core;
    let core = if crate::mcore::has_cyclic_closure_letrec(core) {
        let mut cloned = core.clone();
        crate::mcore::break_cyclic_closure_letrecs(&mut cloned);
        owned_core = cloned;
        &owned_core
    } else {
        core
    };
    let ctor_map = core.ctor_map_named();
    let mut env = SsaFuncEnv::with_capacity(core.funcs.len());
    env.set_count_cycles(count_cycles);
    env.set_safepoints(safepoints);
    let mut existing_fn_names = SymTable::with_capacity(core.funcs.len());
    for f in &core.funcs {
        env.register(f, true);
        existing_fn_names.intern(&f.name);
    }

    let exc_analysis = analyze_exceptions_with_safepoints(core, safepoints);
    let caf_entries = build_caf_entries(core);
    for (caf, _) in &caf_entries {
        env.register_caf(&caf.func);
    }
    let mut lifted_thunks: Vec<LiftedThunk> = Vec::new();
    let mut thunk_counter: usize = 0;
    let mut ssa_funcs = Vec::with_capacity(core.funcs.len());
    let mut alloc_ctor_fields: BTreeMap<(String, VReg), Vec<ValType>> = BTreeMap::new();
    for func in &core.funcs {
        let is_reachable = exc_analysis.is_func_reachable(&func.name);
        let in_checked_context = exc_analysis.any_reachable_throw && is_reachable;
        let (mut ssa, mut ctor_fields) = measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.ssa_lower_func_us),
            || {
                lower_func(
                    func,
                    &core.syms,
                    &[],
                    &[],
                    &ctor_map,
                    &core.host_effects,
                    &env,
                    &exc_analysis,
                    is_reachable,
                    in_checked_context,
                    &mut lifted_thunks,
                    &mut thunk_counter,
                    &mut existing_fn_names,
                    stats,
                )
            },
        )?;
        if optimize {
            optimize_ssa_func(
                &mut ssa,
                &env,
                &mut ctor_fields,
                stats,
                timings.as_deref_mut(),
                worklist_dce,
                simd_width,
            );
        }
        for (v, fts) in ctor_fields {
            alloc_ctor_fields.insert((ssa.name.clone(), v), fts);
        }
        ssa_funcs.push(ssa);
    }
    for (caf, entry) in &caf_entries {
        env.register(entry, false);
        existing_fn_names.intern(&entry.name);
        let is_reachable = exc_analysis.is_func_reachable(&caf.func);
        let in_checked_context = exc_analysis.any_reachable_throw && is_reachable;
        let (mut ssa, mut ctor_fields) = lower_func(
            entry,
            &core.syms,
            &[],
            &[],
            &ctor_map,
            &core.host_effects,
            &env,
            &exc_analysis,
            is_reachable,
            in_checked_context,
            &mut lifted_thunks,
            &mut thunk_counter,
            &mut existing_fn_names,
            stats,
        )?;
        if optimize {
            optimize_ssa_func(
                &mut ssa,
                &env,
                &mut ctor_fields,
                stats,
                timings.as_deref_mut(),
                worklist_dce,
                simd_width,
            );
        }
        for (v, fts) in ctor_fields {
            alloc_ctor_fields.insert((ssa.name.clone(), v), fts);
        }
        ssa_funcs.push(ssa);
    }
    let mut idx = 0usize;
    while idx < lifted_thunks.len() {
        let lifted = lifted_thunks[idx].clone();
        idx += 1;
        env.register(&lifted.func, false);
        let (mut ssa, mut ctor_fields) = measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.ssa_lower_func_us),
            || {
                lower_func(
                    &lifted.func,
                    &core.syms,
                    &lifted.captures,
                    &lifted.cap_exc_facts,
                    &ctor_map,
                    &core.host_effects,
                    &env,
                    &exc_analysis,
                    lifted.parent_is_reachable,
                    lifted.parent_in_checked_context,
                    &mut lifted_thunks,
                    &mut thunk_counter,
                    &mut existing_fn_names,
                    stats,
                )
            },
        )?;
        if optimize {
            optimize_ssa_func(
                &mut ssa,
                &env,
                &mut ctor_fields,
                stats,
                timings.as_deref_mut(),
                worklist_dce,
                simd_width,
            );
        }
        for (v, fts) in ctor_fields {
            alloc_ctor_fields.insert((ssa.name.clone(), v), fts);
        }
        ssa_funcs.push(ssa);
    }
    let mut program = SsaProgram {
        closure_cycles: Default::default(),
        funcs: ssa_funcs,
        ctors: ctor_map,
        host_effects: core.host_effects.clone(),
        reachable_ctors: Some(crate::mcore::collect_reachable_ctors(core)),
        origins: core.origins.clone(),
        thunk_origins: lifted_thunks
            .iter()
            .filter_map(|t| t.origin.map(|o| (t.func.name.clone(), o)))
            .collect(),
        cafs: caf_entries.iter().map(|(caf, _)| caf.clone()).collect(),
    };
    cleanup_dead_exc_checks(&mut program);
    if optimize && worklist_dce {
        measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.compact_cfg_us),
            || {
                compact_cfg(&mut program);
            },
        );
    }
    if optimize {
        escape::forward_forces_of_constructors(&mut program);
    }
    split_yield_thunks(&mut program, &mut alloc_ctor_fields);
    let type_analysis = measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.infer_vreg_types_us),
        || {
            let mut analysis =
                infer_vreg_types_with_analysis(&mut program, &alloc_ctor_fields, stats);
            exact::expand_exact_ops(&mut program, continues_after_failure, stats)?;
            // The library makes no constructors.
            analysis
                .ctor_layouts
                .resize_with(program.funcs.len(), Default::default);
            split_closure_cycles(&mut program, &mut analysis.ctor_layouts);
            insert_uniform_boxing_with_layouts(
                &mut program,
                &alloc_ctor_fields,
                &analysis.ctor_layouts,
                stats,
            );
            finish_cycle_funcs(&mut program);
            separate_closure_entries(&mut program);
            if safepoints {
                insert_safepoints(&mut program);
            }
            Ok::<_, LowerError>(analysis)
        },
    )?;
    debug_assert_eq!(type_analysis.closed_ctor_analysis_runs, 1);
    let ownership = measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.insert_shared_dups_us),
        || analyze_ownership_and_borrowing(&mut program),
    );
    let reuse_plans = measure_slot_us(
        if optimize {
            timings.map(|t| &mut t.analyze_uniqueness_us)
        } else {
            None
        },
        || {
            plan_reuse_and_uniqueness(
                &mut program,
                &type_analysis.ctor_layouts,
                &ownership,
                optimize,
                stats,
            )
        },
    );
    insert_perceus_rc(&mut program, &ownership, reuse_plans, stats);
    debug_assert!(
        verify_uniform_representation(&program).is_ok(),
        "ADR 0053/0067 mSSA verification failed after boxing: {:?}",
        verify_uniform_representation(&program)
    );
    debug_assert!(
        check_reuse_windows(&program).is_empty(),
        "ADR 0209 I9: {:?}",
        check_reuse_windows(&program)
    );
    debug_assert!(
        !safepoints || verify_safepoints(&program).is_ok(),
        "ADR 0250 safepoint verification failed: {:?}",
        verify_safepoints(&program)
    );
    Ok(program)
}

fn optimize_ssa_func(
    ssa: &mut SsaFunc,
    env: &SsaFuncEnv,
    ctor_fields: &mut BTreeMap<VReg, Vec<ValType>>,
    stats: &mut OptimizationStats,
    mut timings: Option<&mut PassTimingUs>,
    worklist_dce: bool,
    simd_width: Option<SimdWidth>,
) {
    measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.compact_cfg_us),
        || {
            if worklist_dce {
                cfg::compact_func(ssa);
            }
        },
    );
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.if_convert_diamonds_us),
        || if_convert_diamonds(ssa, Some(env), stats),
    );
    measure_slot_us(timings.as_deref_mut().map(|t| &mut t.licm_ssa_us), || {
        licm_ssa_impl(ssa, Some(env), stats);
    });
    measure_slot_us(timings.as_deref_mut().map(|t| &mut t.cse_ssa_us), || {
        cse_ssa_impl(ssa, PuritySource::Env(env), stats);
        reassociate_int_ops_impl(ssa, SmallIntSource::Env(env), stats);
        cse_ssa_impl(ssa, PuritySource::Env(env), stats);
        prune_loop_block_args_and_dce(ssa, ctor_fields, worklist_dce);
    });
    if let Some(width) = simd_width {
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.vectorize_loops_ssa_us),
            || vectorize_loops_ssa(ssa, width, stats),
        );
        measure_slot_us(timings.map(|t| &mut t.cse_ssa_us), || {
            prune_loop_block_args_and_dce(ssa, ctor_fields, worklist_dce);
        });
    }
}

/// Whether some cell takes part in the cycle collection of an output that has one: a cell of a
/// recursive binding, or, with `refs`, a mutable cell or array (ADR 0209).
#[must_use]
pub fn program_has_candidates(program: &SsaProgram, refs: bool) -> bool {
    program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| match i {
            SsaInst::MakeCyclic { .. } => true,
            SsaInst::UnOp {
                op: PrimOp::RefNew | PrimOp::ArrayUnshare,
                ..
            }
            | SsaInst::BinOp {
                op: PrimOp::ArrayNew,
                ..
            } => refs,
            _ => false,
        })
}

/// Returns `true` if `program` contains any mutable reference, array, or byte-array ops.
#[must_use]
pub fn program_has_mut_ops(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::UnOp {
                        op: PrimOp::RefNew
                            | PrimOp::RefGet
                            | PrimOp::ArrayLen
                            | PrimOp::ArrayUnshare
                            | PrimOp::BytesNew
                            | PrimOp::BytesLen,
                        ..
                    } | SsaInst::BinOp {
                        op: PrimOp::RefSet
                            | PrimOp::ArrayNew
                            | PrimOp::ArrayGet
                            | PrimOp::BytesGet
                            | PrimOp::BytesGetU32,
                        ..
                    } | SsaInst::TriOp {
                        op: PrimOp::ArraySet | PrimOp::BytesSet | PrimOp::BytesSetU32,
                        ..
                    } | SsaInst::BytesCopy { .. }
                        | SsaInst::BytesFill { .. }
                )
            })
        })
    })
}

/// Returns `true` if `program` contains `ArrayUnshare` (root ADR 0316).
#[must_use]
pub fn program_unshares_arrays(program: &SsaProgram) -> bool {
    program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| {
            matches!(
                i,
                SsaInst::UnOp {
                    op: PrimOp::ArrayUnshare,
                    ..
                }
            )
        })
}

/// Returns `true` if `program` contains any exception instructions.
#[must_use]
pub fn program_has_exceptions(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::ExcThrow { .. } | SsaInst::ExcCheck { .. } | SsaInst::ExcTake { .. }
                )
            })
        })
    })
}

#[cfg(test)]
mod adr0105_tests {
    use super::*;

    fn collect_inputs(inst: &SsaInst) -> Vec<VReg> {
        let mut out = Vec::new();
        for_each_inst_input(inst, |r| out.push(r));
        out
    }

    #[test]
    fn adr0105_i2_for_each_inst_input_matches_legacy_order() {
        assert_eq!(
            collect_inputs(&SsaInst::ConstInt { dst: 0, val: 42 }),
            Vec::<VReg>::new()
        );
        assert_eq!(
            collect_inputs(&SsaInst::UnOp {
                dst: 1,
                op: PrimOp::Neg,
                kind: IntKind::Unresolved,
                arg: 7,
            }),
            vec![7]
        );
        assert_eq!(
            collect_inputs(&SsaInst::BinOp {
                dst: 2,
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                lhs: 3,
                rhs: 4,
            }),
            vec![3, 4]
        );
        assert_eq!(
            collect_inputs(&SsaInst::TriOp {
                dst: 5,
                op: PrimOp::ArraySet,
                arg0: 10,
                arg1: 11,
                arg2: 12,
            }),
            vec![10, 11, 12]
        );
        assert_eq!(
            collect_inputs(&SsaInst::Select {
                dst: 6,
                cond: 1,
                then_val: 2,
                else_val: 3,
            }),
            vec![1, 2, 3]
        );
        assert_eq!(
            collect_inputs(&SsaInst::AllocReuse {
                dst: 8,
                token: 99,
                tag: 1,
                fields: vec![],
                guaranteed_unique: false,
            }),
            vec![99]
        );
        assert_eq!(
            collect_inputs(&SsaInst::AllocReuse {
                dst: 8,
                token: 99,
                tag: 1,
                fields: vec![10, 20, 30, 40, 50],
                guaranteed_unique: true,
            }),
            vec![99, 10, 20, 30, 40, 50]
        );
        assert_eq!(
            collect_inputs(&SsaInst::ApplyClosure {
                dst: 9,
                closure: 55,
                args: vec![1, 2, 3],
            }),
            vec![55, 1, 2, 3]
        );
    }
}
