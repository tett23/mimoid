mod codegen;
mod cycles;
mod entry;
mod inspect;
mod runtime_drop;
mod runtime_emit;
mod suspend;
mod wasi_host;

use codegen::{WasmEmitEnv, WasmFuncLookup, WasmFuncMeta, build_ssa_func_body};
use cycles::{CYCLE_DATA_BYTES, CycleFns};
use entry::{EntryTarget, UncaughtReport, build_wasip1_start, build_wasip2_run};
pub use inspect::inspect_wasm_sizes;
use runtime_drop::{build_rt_drop, build_rt_dup, build_rt_free_cell};
use runtime_emit::{
    build_bounce_adapter, build_closure_adapter, build_rt_append, build_rt_apply1,
    build_rt_apply1_step, build_rt_array_get, build_rt_array_new, build_rt_array_set,
    build_rt_array_unshare, build_rt_bytes_copy, build_rt_bytes_fill, build_rt_bytes_new,
    build_rt_bytes_set, build_rt_bytes_set_u32, build_rt_char_to_str, build_rt_drop_reuse,
    build_rt_force, build_rt_int_to_str, build_rt_list_length, build_rt_list_range,
    build_rt_list_reverse, build_rt_ref_get, build_rt_ref_new, build_rt_ref_set, build_rt_str_eq,
    build_rt_str_slice, build_rt_thunk_id,
};

use crate::wasm_embed::{
    DEFAULT_CYCLIC_MESSAGE, FREELIST_BINS, FREELIST_TABLE_BYTES, GL_ERROR, GL_FUEL, HostImportSpec,
    LibExitGlobals, OnAllocFailure, SCRATCH_HOST_COST_ADDR, SCRATCH_RESERVED_BYTES, WasmCafCell,
    WasmCyclicExe, WasmCyclicReport, WasmRuntimeFailExe, append_before_end, build_lib_exit_wrapper,
    build_rt_alloc_impl, build_rt_alloc_mt, build_rt_box_opaque, build_rt_consume_fuel,
    build_rt_cyclic_report, build_rt_enter_call, build_rt_exact_finish, build_rt_exact_new,
    build_rt_exact_to_str, build_rt_exact_umulh, build_rt_exit_call, build_rt_global_get_i32,
    build_rt_heap_in_use, build_rt_heap_in_use_mt, build_rt_last_error,
    build_rt_list_range_precheck, build_rt_remaining_fuel, build_rt_reset_heap,
    build_rt_runtime_fail, build_rt_set_limits, cyclic_reset_instrs, emit_caf_cell_init_mt,
    emit_wasm_spin_lock, emit_wasm_spin_unlock, exc_reset_instrs, push_atomic_load_i32,
    push_atomic_notify, push_atomic_rmw_add_i32, push_atomic_rmw_cmpxchg_i32,
    push_atomic_rmw_sub_i32, push_atomic_store_i32, push_atomic_wait32, wasm_runtime_fail_code,
};
use crate::wasm_embed::{
    ERR_UNCAUGHT_EXCEPTION, UNCAUGHT_EXCEPTION_MESSAGE, push_runtime_error_exit, push_static_iov,
};
pub use mimoid_ir::TailCallMode;
use mimoid_ir::builtins::ValType;
use mimoid_ir::cycle_rt::{
    CellRange, CycleSettings, collect_routine, new_candidate_routine, unlink_candidate_routine,
};
use mimoid_ir::mcore::{LowerError, PrimOp};
use mimoid_ir::mssa::{
    BlockId, CAF_CELL_BYTES, ConcurrencyMode, RuntimeFailure, SimdBinOpKind, SimdElem,
    SimdReduceKind, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_BIGINT, TAG_BOXED_F64,
    TAG_BOXED_I64, TAG_HOST_OPAQUE, TAG_THUNK, TAG_TRAMP_DONE, TAG_TRAMP_MORE,
    THUNK_STATE_BLACKHOLE, THUNK_STATE_EVALUATED, THUNK_STATE_EVALUATING, THUNK_STATE_UNFORCED,
    VReg, caf_entry_name, const_int_regs, program_has_candidates, program_has_exceptions,
    program_has_mut_ops, program_unshares_arrays,
};
use mimoid_ir::profiler::{WasmFuncSize, WasmSectionSize, WasmSizeSummary};
use mimoid_ir::sym::{RefSymTable, SymMap};
use mimoid_ir::{
    AbiManifest, CompileOptions, MeteringMode, RtHostEffects, TargetTriple, TrapMode, WasmStackMode,
};
use std::collections::{BTreeMap, BTreeSet};
use suspend::{SuspendEnv, suspend_on_heap};
use wasi_host::WasiHostFns;

pub(crate) const VALTYPE_I32: u8 = 0x7F;
pub(crate) const VALTYPE_I64: u8 = 0x7E;
pub(crate) const VALTYPE_V128: u8 = 0x7B;
pub(crate) const BLOCKTYPE_EMPTY: u8 = 0x40;
pub(super) const TAG_STRING: i32 = 0x5354_5200_u32 as i32; // "STR\0"
pub(super) const TAG_CLOSURE: i32 = 0x434C_4F53_u32 as i32; // "CLOS"
pub(super) const TAG_MUTREF: i32 = 0x4D52_4546_u32 as i32; // "MREF"
pub(super) const TAG_MUTARRAY: i32 = 0x4D41_5252_u32 as i32; // "MARR"
pub(super) const TAG_BYTEARRAY: i32 = 0x4241_5252_u32 as i32; // "BARR"

pub(crate) const DATA_BASE: i32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasmFlavor {
    UnknownUnknown,
    SharedImport,
    WasiP1,
    ComponentCore,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RtFns {
    /// The address of the cell that every trampoline shares (ADR 0264).
    pub(super) bounce_slot: Option<i32>,
    pub(super) alloc: u32,
    pub(super) drop_reuse: u32,
    pub(super) append: u32,
    pub(super) str_eq: u32,
    pub(super) apply1: u32,
    list_length: u32,
    list_reverse: u32,
    pub(super) list_range: u32,
    apply1_step: u32,
    dup: u32,
    drop: u32,
}

impl RtFns {
    const fn with_base(base: u32) -> Self {
        Self {
            bounce_slot: None,
            alloc: base,
            drop_reuse: base + 1,
            append: base + 2,
            str_eq: base + 3,
            apply1: base + 4,
            list_length: base + 5,
            list_reverse: base + 6,
            list_range: base + 7,
            apply1_step: base + 8,
            dup: base + 9,
            drop: base + 10,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ThunkContGlobals {
    pub(super) yield_child: u32, // mut i64
    pub(super) yield_cont: u32,  // mut i64 (table_idx + 1, 0 = none)
    pub(super) cont_head: u32,   // mut i32 (ForceContChunk ptr, 0 = none)
    pub(super) cont_len: u32,    // mut i32 (live ForceContFrame count)
    pub(super) cont_free: u32,   // mut i32 (freelist head of emptied ForceContChunks)
}

/// Helpers of the exact-integer library (root ADR 0185).
#[derive(Debug, Clone, Copy)]
pub(super) struct ExactRt {
    /// The allocator that returns 0 without the memory.
    alloc: u32,
    pub(super) new: u32,
    pub(super) finish: u32,
    pub(super) to_str: u32,
    pub(super) umulh: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ExtraRtFns {
    reset_heap: Option<u32>,
    heap_in_use: Option<u32>,
    set_limits: Option<u32>,
    remaining_fuel: Option<u32>,
    last_error: Option<u32>,
    pub(super) consume_fuel: Option<u32>,
    pub(super) enter_call: Option<u32>,
    pub(super) exit_call: Option<u32>,
    pub(super) box_opaque: Option<u32>,
    pub(super) force: Option<u32>,
    thunk_id: Option<u32>,
    pub(super) char_to_str: Option<u32>,
    pub(super) int_to_str: Option<u32>,
    pub(super) str_slice: Option<u32>,
    pub(super) runtime_fail: Option<u32>,
    pub(super) exact: Option<ExactRt>,
    pub(super) ref_new: Option<u32>,
    pub(super) ref_get: Option<u32>,
    pub(super) ref_set: Option<u32>,
    pub(super) array_new: Option<u32>,
    pub(super) array_get: Option<u32>,
    pub(super) array_set: Option<u32>,
    pub(super) array_unshare: Option<u32>,
    pub(super) bytes_new: Option<u32>,
    pub(super) bytes_set: Option<u32>,
    pub(super) bytes_copy: Option<u32>,
    pub(super) bytes_set_u32: Option<u32>,
    pub(super) bytes_fill: Option<u32>,
    /// `$rt_cyclic_report(cell: i32)` (ADR 0161).
    cyclic_report: Option<u32>,
    /// `__mimoid_last_error` for library output without metering (ADR 0161).
    last_error_lib: Option<u32>,
    /// `__mimoid_last_error_origin` (ADR 0161).
    last_error_origin: Option<u32>,
    /// `__mimoid_collect_cycles` of a library, and what the collection needs when the program
    /// makes candidates (ADR 0209).
    collect_cycles: Option<u32>,
    pub(super) cycle: Option<CycleFns>,
    cycle_state: Option<u32>,
}

pub(super) const RT_HELPER_COUNT: u32 = 11;

pub fn emit_wasm(program: &SsaProgram, tail_mode: TailCallMode) -> Result<Vec<u8>, LowerError> {
    let opts = CompileOptions {
        tail_call_mode: tail_mode,
        ..CompileOptions::default()
    };
    emit_wasm_with_flavor(program, &opts, None, WasmFlavor::UnknownUnknown, None).map(|(b, _)| b)
}

pub fn emit_wasm_wasip1(
    program: &SsaProgram,
    tail_mode: TailCallMode,
) -> Result<Vec<u8>, LowerError> {
    let opts = CompileOptions {
        tail_call_mode: tail_mode,
        target: TargetTriple::Wasm32Wasip1,
        ..CompileOptions::default()
    };
    emit_wasm_with_flavor(program, &opts, None, WasmFlavor::WasiP1, None).map(|(b, _)| b)
}

pub fn emit_wasm_with_options(
    program: &SsaProgram,
    opts: &CompileOptions,
    abi: &AbiManifest,
) -> Result<Vec<u8>, LowerError> {
    emit_wasm_with_imports(program, opts, abi, None)
}

/// Emits a library-mode Wasm module importing `env.memory` as shared memory (ADR 0095).
pub fn emit_wasm_with_shared_memory_import(
    program: &SsaProgram,
    opts: &CompileOptions,
    abi: &AbiManifest,
) -> Result<Vec<u8>, LowerError> {
    emit_wasm_with_flavor(program, opts, Some(abi), WasmFlavor::SharedImport, None).map(|(b, _)| b)
}

pub fn emit_wasm_with_imports(
    program: &SsaProgram,
    opts: &CompileOptions,
    abi: &AbiManifest,
    host_imports: Option<WasmHostImportCollection>,
) -> Result<Vec<u8>, LowerError> {
    let flavor = match opts.target {
        TargetTriple::Wasm32UnknownUnknown => WasmFlavor::UnknownUnknown,
        TargetTriple::Wasm32Wasip1
            if opts.emit.is_library() || opts.emit == mimoid_ir::EmitKind::Obj =>
        {
            WasmFlavor::UnknownUnknown
        }
        TargetTriple::Wasm32Wasip1 => WasmFlavor::WasiP1,
        TargetTriple::Wasm32Wasip2 => WasmFlavor::ComponentCore,
        _ => return Err(LowerError::new("not a wasm target")),
    };
    emit_wasm_with_flavor(program, opts, Some(abi), flavor, host_imports).map(|(b, _)| b)
}

pub fn emit_wasm_for_component(
    program: &SsaProgram,
    tail_mode: TailCallMode,
) -> Result<(Vec<u8>, u32), LowerError> {
    let opts = CompileOptions {
        tail_call_mode: tail_mode,
        ..CompileOptions::default()
    };
    emit_component_core_with_imports(program, &opts, None)
}

pub(crate) fn emit_component_core_with_imports(
    program: &SsaProgram,
    opts: &CompileOptions,
    host_imports: Option<WasmHostImportCollection>,
) -> Result<(Vec<u8>, u32), LowerError> {
    let opts = CompileOptions {
        tail_call_mode: opts.tail_call_mode,
        target: TargetTriple::Wasm32Wasip2,
        wasm_stack: opts.wasm_stack,
        wasm_suspend: opts.wasm_suspend,
        ..CompileOptions::default()
    };
    emit_wasm_with_flavor(
        program,
        &opts,
        None,
        WasmFlavor::ComponentCore,
        host_imports,
    )
}

pub struct WasmHostImportCollection {
    imports: Vec<HostImportSpec>,
    relative_indices: BTreeMap<(String, String), u32>,
    opaque_type_ids: BTreeMap<String, u32>,
}

pub fn collect_wasm_host_imports(
    program: &SsaProgram,
    default_module: &str,
) -> WasmHostImportCollection {
    let mut imports: Vec<HostImportSpec> = Vec::new();
    let mut index_map: BTreeMap<(String, String), u32> = BTreeMap::new();
    let mut opaque_ids: BTreeMap<String, u32> = BTreeMap::new();
    let mut next_opaque_id = 1u32;

    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::HostOpaqueLit { type_tag, .. } => {
                        opaque_ids.entry(type_tag.clone()).or_insert_with(|| {
                            let id = next_opaque_id;
                            next_opaque_id += 1;
                            id
                        });
                    }
                    SsaInst::HostCall {
                        op,
                        import_module,
                        import_name,
                        args,
                        metered,
                        purity,
                        ..
                    } => {
                        let m = import_module
                            .as_deref()
                            .unwrap_or(default_module)
                            .to_owned();
                        let n = import_name.clone().unwrap_or_else(|| op.replace('.', "_"));
                        let key = (m.clone(), n.clone());
                        if let std::collections::btree_map::Entry::Vacant(e) = index_map.entry(key)
                        {
                            e.insert(imports.len() as u32);
                            imports.push(HostImportSpec {
                                module: m,
                                name: n,
                                param_count: args.len(),
                                metered: *metered,
                                purity: *purity,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    WasmHostImportCollection {
        imports,
        relative_indices: index_map,
        opaque_type_ids: opaque_ids,
    }
}

fn emit_wasm_with_flavor(
    program: &SsaProgram,
    opts: &CompileOptions,
    abi: Option<&AbiManifest>,
    flavor: WasmFlavor,
    host_imports: Option<WasmHostImportCollection>,
) -> Result<(Vec<u8>, u32), LowerError> {
    let tail_mode = opts.tail_call_mode;
    let is_mt = opts.concurrency == ConcurrencyMode::MultiThread;
    let metering_active = opts.limits.metering != MeteringMode::Disabled;
    let lib_mode = matches!(
        flavor,
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport
    );
    let mut out = Vec::new();
    out.extend_from_slice(b"\0asm\x01\x00\x00\x00");

    let WasmHostImportCollection {
        imports: mut host_imports,
        relative_indices: mut host_import_rel,
        opaque_type_ids,
    } = host_imports
        .unwrap_or_else(|| collect_wasm_host_imports(program, &opts.host_import_module));
    let wasi_host = if flavor == WasmFlavor::WasiP1 && opts.rt_host_effects == RtHostEffects::Wasi {
        let provided = WasiHostFns::take_from(&mut host_imports)?;
        host_import_rel = host_imports
            .iter()
            .zip(0u32..)
            .map(|(h, rel)| ((h.module.clone(), h.name.clone()), rel))
            .collect();
        provided
    } else {
        WasiHostFns::default()
    };
    let wasi_import_count: u32 = match flavor {
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => 0,
        WasmFlavor::WasiP1 => 2 + wasi_host.wasi_imports().len() as u32,
        WasmFlavor::ComponentCore => 3,
    };
    let mut host_import_indices: BTreeMap<(String, String), u32> = BTreeMap::new();
    for (k, rel) in &host_import_rel {
        host_import_indices.insert(k.clone(), wasi_import_count + *rel);
    }
    let import_func_count = wasi_import_count + host_imports.len() as u32;
    let mut rt = RtFns::with_base(import_func_count);

    let needs_opaque_helper = !opaque_type_ids.is_empty()
        || program.funcs.iter().any(|f| {
            f.blocks.iter().any(|b| {
                b.insts.iter().any(|i| {
                    matches!(
                        i,
                        SsaInst::HostCall {
                            ret_type: ValType::HostOpaque,
                            ..
                        }
                    )
                })
            })
        });
    let needs_exact_helpers = program.funcs.iter().any(|f| {
        f.ret_type == ValType::SmallInt
            || f.vreg_types.contains(&ValType::SmallInt)
            || f.blocks.iter().any(|b| {
                b.insts
                    .iter()
                    .any(|i| matches!(i, SsaInst::BigIntLit { .. }))
            })
    });
    let needs_heap_check = metering_active || opts.limits.heap_limit_bytes.is_some();
    let needs_scratch = metering_active && host_imports.iter().any(|h| h.metered);
    let has_thunks = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::AllocThunk { .. } | SsaInst::Force { .. } | SsaInst::ThunkYield { .. }
                )
            })
        })
    });
    let has_thunk_yield = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::ThunkYield { .. }))
        })
    });
    let has_str_ext_prims = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::UnOp {
                        op: PrimOp::CharToStr | PrimOp::IntToStr,
                        ..
                    } | SsaInst::TriOp {
                        op: PrimOp::StrSlice,
                        ..
                    }
                )
            })
        })
    });
    let has_mut_ops = program_has_mut_ops(program);
    let has_exceptions = program_has_exceptions(program);
    let has_candidates = program_has_candidates(program, opts.counts_mutable_cells());
    if has_candidates && is_mt {
        return Err(LowerError::new("this output has no cycle collection"));
    }
    let cycle_settings = has_candidates.then_some(opts.cycle_settings);
    let base_after_heap = if needs_heap_check { 7 } else { 1 };
    let (exc_active_gl, exc_val_gl) = if has_exceptions {
        (Some(base_after_heap), Some(base_after_heap + 1))
    } else {
        (None, None)
    };
    // The collection of an executable starts by the bytes in use, too.
    let gl_heap_in_use = if lib_mode || has_candidates {
        Some(base_after_heap + if has_exceptions { 2 } else { 0 })
    } else {
        None
    };
    let has_local_allocs = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::AllocCon { is_local: true, .. }))
        })
    });
    let gl_local_sp = if has_local_allocs {
        Some(
            base_after_heap
                + if has_exceptions { 2 } else { 0 }
                + u32::from(gl_heap_in_use.is_some()),
        )
    } else {
        None
    };
    let gl_tid = if is_mt {
        Some(
            base_after_heap
                + if has_exceptions { 2 } else { 0 }
                + u32::from(gl_heap_in_use.is_some())
                + u32::from(gl_local_sp.is_some()),
        )
    } else {
        None
    };
    let cont_globals = if !is_mt && has_thunk_yield {
        let base = base_after_heap
            + if has_exceptions { 2 } else { 0 }
            + u32::from(gl_heap_in_use.is_some())
            + u32::from(gl_local_sp.is_some())
            + u32::from(gl_tid.is_some());
        Some(ThunkContGlobals {
            yield_child: base,
            yield_cont: base + 1,
            cont_head: base + 2,
            cont_len: base + 3,
            cont_free: base + 4,
        })
    } else {
        None
    };

    // Error globals for cyclic thunks and library readers without metering (ADR 0161).
    // `SsaTerm::RuntimeFail` also records its error value in `$error` (root ADR 0163).
    let runtime_failures: Vec<RuntimeFailure> = RuntimeFailure::ALL
        .into_iter()
        .filter(|&kind| {
            program.funcs.iter().any(|f| {
                f.blocks
                    .iter()
                    .any(|b| matches!(b.term, SsaTerm::RuntimeFail { code } if code == kind))
            })
        })
        .collect();
    let has_runtime_fail = !runtime_failures.is_empty();
    let needs_error_globals = has_thunks || lib_mode || has_runtime_fail;
    let base_global_count = (if needs_heap_check { 7 } else { 1 })
        + if has_exceptions { 2 } else { 0 }
        + u32::from(gl_heap_in_use.is_some())
        + u32::from(gl_local_sp.is_some())
        + u32::from(gl_tid.is_some())
        + if cont_globals.is_some() { 5 } else { 0 };
    let gl_error_extra = (needs_error_globals && !needs_heap_check).then_some(base_global_count);
    let gl_error = if needs_heap_check {
        Some(GL_ERROR)
    } else {
        gl_error_extra
    };
    let gl_error_origin =
        needs_error_globals.then(|| base_global_count + u32::from(gl_error_extra.is_some()));
    // `$lib_call_depth`: the exported functions of a library that may throw are wrapped to
    // report an exception that leaves the outermost call (ADR 0193).
    let gl_lib_depth = (lib_mode && has_exceptions).then(|| {
        base_global_count
            + u32::from(gl_error_extra.is_some())
            + u32::from(gl_error_origin.is_some())
    });

    let mut extra_rt = ExtraRtFns::default();
    let mut next_rt = import_func_count + RT_HELPER_COUNT;
    let mut alloc_extra = || {
        let id = next_rt;
        next_rt += 1;
        id
    };
    if lib_mode {
        extra_rt.reset_heap = Some(alloc_extra());
        extra_rt.heap_in_use = Some(alloc_extra());
    }
    if metering_active {
        extra_rt.set_limits = Some(alloc_extra());
        extra_rt.remaining_fuel = Some(alloc_extra());
        extra_rt.last_error = Some(alloc_extra());
        extra_rt.consume_fuel = Some(alloc_extra());
        extra_rt.enter_call = Some(alloc_extra());
        extra_rt.exit_call = Some(alloc_extra());
    }
    if needs_opaque_helper {
        extra_rt.box_opaque = Some(alloc_extra());
    }
    let trap_on_error = !metering_active || opts.limits.trap_mode == TrapMode::WasmTrap;
    // Cyclic thunks are reported regardless of metering; only `TrapMode` decides the trap (ADR 0161).
    let force_trap = opts.limits.trap_mode == TrapMode::WasmTrap;
    let needs_thunk_id = !is_mt && has_thunks && (has_exceptions || !trap_on_error || !force_trap);
    if has_thunks {
        extra_rt.force = Some(alloc_extra());
        if needs_thunk_id {
            extra_rt.thunk_id = Some(alloc_extra());
        }
    }
    if has_str_ext_prims {
        extra_rt.char_to_str = Some(alloc_extra());
        extra_rt.int_to_str = Some(alloc_extra());
        extra_rt.str_slice = Some(alloc_extra());
    }
    if has_mut_ops {
        extra_rt.ref_new = Some(alloc_extra());
        extra_rt.ref_get = Some(alloc_extra());
        extra_rt.ref_set = Some(alloc_extra());
        extra_rt.array_new = Some(alloc_extra());
        extra_rt.array_get = Some(alloc_extra());
        extra_rt.array_set = Some(alloc_extra());
        extra_rt.bytes_new = Some(alloc_extra());
        extra_rt.bytes_set = Some(alloc_extra());
        extra_rt.bytes_copy = Some(alloc_extra());
        extra_rt.bytes_set_u32 = Some(alloc_extra());
        extra_rt.bytes_fill = Some(alloc_extra());
    }
    if program_unshares_arrays(program) {
        extra_rt.array_unshare = Some(alloc_extra());
    }
    if needs_exact_helpers {
        extra_rt.exact = Some(ExactRt {
            alloc: alloc_extra(),
            new: alloc_extra(),
            finish: alloc_extra(),
            to_str: alloc_extra(),
            umulh: alloc_extra(),
        });
    }
    if has_runtime_fail {
        extra_rt.runtime_fail = Some(alloc_extra());
    }
    if has_thunks {
        extra_rt.cyclic_report = Some(alloc_extra());
    }
    if lib_mode {
        if !metering_active {
            extra_rt.last_error_lib = Some(alloc_extra());
        }
        extra_rt.last_error_origin = Some(alloc_extra());
    }
    if has_candidates || (lib_mode && !is_mt && !opts.cycle_settings.off) {
        extra_rt.collect_cycles = Some(alloc_extra());
    }
    if has_candidates {
        extra_rt.cycle = Some(CycleFns {
            collect: extra_rt.collect_cycles.expect("allocated with candidates"),
            new: alloc_extra(),
            unlink: alloc_extra(),
            blocks_new: alloc_extra(),
            blocks_free: alloc_extra(),
            free_cell: alloc_extra(),
        });
        if opts.cycle_settings.check {
            extra_rt.cycle_state = Some(alloc_extra());
        }
    }
    let user_fn_base = next_rt;

    let mut closure_target_names: BTreeSet<&str> = BTreeSet::new();
    let mut bounce_target_names: BTreeSet<&str> = BTreeSet::new();
    let mut thunk_target_names: BTreeSet<&str> = BTreeSet::new();
    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { func: target, .. } => {
                        closure_target_names.insert(target.as_str());
                    }
                    SsaInst::MakeBounceClosure { func: target, .. } => {
                        bounce_target_names.insert(target.as_str());
                    }
                    SsaInst::AllocThunk { func: target, .. }
                    | SsaInst::ThunkYield {
                        cont_func: target, ..
                    } => {
                        thunk_target_names.insert(target.as_str());
                    }
                    _ => {}
                }
            }
        }
    }
    // CAF entries live in the thunk table so a CAF cell can hold their index at `+16` (ADR 0162).
    let func_name_set: BTreeSet<&str> = program.funcs.iter().map(|f| f.name.as_str()).collect();
    let caf_entry_names: Vec<(String, Option<u32>, String)> = program
        .cafs
        .iter()
        .map(|c| {
            (
                c.func.clone(),
                c.origin.map(|o| o.0),
                caf_entry_name(&c.func),
            )
        })
        .filter(|(_, _, entry)| func_name_set.contains(entry.as_str()))
        .collect();
    for (_, _, entry) in &caf_entry_names {
        if let Some(name) = func_name_set.get(entry.as_str()) {
            thunk_target_names.insert(name);
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for func in &program.funcs {
            if closure_target_names.contains(func.name.as_str())
                && let Some(sf) = func.step_func.as_deref()
                && closure_target_names.insert(sf)
            {
                changed = true;
            }
        }
    }

    let mut fn_syms = RefSymTable::with_capacity(program.funcs.len());
    let mut fn_meta = Vec::with_capacity(program.funcs.len());
    let mut adapter_funcs: Vec<&SsaFunc> = Vec::new();
    let adapter_base = user_fn_base + program.funcs.len() as u32;
    for (i, func) in program.funcs.iter().enumerate() {
        let adapter_idx =
            if !func.params.is_empty() && closure_target_names.contains(func.name.as_str()) {
                let table_idx = adapter_funcs.len() as u32;
                adapter_funcs.push(func);
                Some(table_idx)
            } else {
                None
            };
        let id = fn_syms.intern(&func.name);
        let entry = WasmFuncMeta {
            wasm_idx: user_fn_base + i as u32,
            arity: func.params.len(),
            adapter_idx,
            bounce_adapter_idx: None,
            thunk_table_idx: None,
            step_id: -1,
        };
        let idx = id.as_usize();
        if idx < fn_meta.len() {
            fn_meta[idx] = entry;
        } else {
            fn_meta.push(entry);
        }
    }
    let mut bounce_adapter_funcs: Vec<&SsaFunc> = Vec::new();
    for func in &program.funcs {
        if bounce_target_names.contains(func.name.as_str()) {
            let table_idx = (adapter_funcs.len() + bounce_adapter_funcs.len()) as u32;
            bounce_adapter_funcs.push(func);
            if let Some(id) = fn_syms.get(&func.name) {
                fn_meta[id.as_usize()].bounce_adapter_idx = Some(table_idx);
            }
        }
    }
    let mut thunk_table_funcs: Vec<u32> = Vec::new();
    let thunk_id_table_idx: Option<u32> = extra_rt.thunk_id.map(|wasm_idx| {
        let table_idx =
            (adapter_funcs.len() + bounce_adapter_funcs.len() + thunk_table_funcs.len()) as u32;
        thunk_table_funcs.push(wasm_idx);
        table_idx
    });
    for func in &program.funcs {
        if thunk_target_names.contains(func.name.as_str())
            && let Some(id) = fn_syms.get(&func.name)
        {
            let wasm_idx = fn_meta[id.as_usize()].wasm_idx;
            let table_idx =
                (adapter_funcs.len() + bounce_adapter_funcs.len() + thunk_table_funcs.len()) as u32;
            thunk_table_funcs.push(wasm_idx);
            fn_meta[id.as_usize()].thunk_table_idx = Some(table_idx);
        }
    }
    for func in &program.funcs {
        let step_id = if func.returns_bounce {
            fn_syms
                .get(&func.name)
                .and_then(|id| fn_meta[id.as_usize()].adapter_idx)
                .map_or(-1, |id| id as i32)
        } else if let Some(sf) = &func.step_func {
            fn_syms
                .get(sf)
                .and_then(|id| fn_meta[id.as_usize()].adapter_idx)
                .map_or(-1, |id| id as i32)
        } else {
            -1
        };
        if let Some(id) = fn_syms.get(&func.name) {
            fn_meta[id.as_usize()].step_id = step_id;
        }
    }
    let bounce_adapter_base = adapter_base + adapter_funcs.len() as u32;
    let entry_fn_idx = bounce_adapter_base + bounce_adapter_funcs.len() as u32;
    // The host effects that the executable provides itself follow its entry function.
    for (h, idx) in wasi_host.specs().zip(entry_fn_idx + 1..) {
        host_import_indices.insert((h.module.clone(), h.name.clone()), idx);
    }

    // Collect static string/bignum literals and immortal 0-capture closures into Wasm Data segment.
    let mut static_data: Vec<u8> = if needs_scratch {
        vec![0u8; SCRATCH_RESERVED_BYTES as usize]
    } else {
        Vec::new()
    };
    let mut string_addrs: SymMap<i32> = SymMap::new();
    let mut bigint_addrs: BTreeMap<(bool, Vec<u64>), i32> = BTreeMap::new();
    let mut closure_addrs: SymMap<i32> = SymMap::new();
    let mut immortal_closure_targets: BTreeSet<&str> = BTreeSet::new();
    for func in &program.funcs {
        let mut imm_vregs = BTreeSet::new();
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::MakeImmortal { obj } = inst {
                    imm_vregs.insert(*obj);
                }
            }
        }
        if !imm_vregs.is_empty() {
            for bb in &func.blocks {
                for inst in &bb.insts {
                    if let SsaInst::MakeClosure {
                        dst, func: target, ..
                    } = inst
                        && imm_vregs.contains(dst)
                    {
                        immortal_closure_targets.insert(target.as_str());
                    }
                }
            }
        }
    }
    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::ConstStr { text, .. } if !string_addrs.contains_key(text) => {
                        let addr = DATA_BASE + static_data.len() as i32;
                        string_addrs.insert(text, addr);
                        // Header: [rc=i32::MAX, tag=TAG_STRING, byte_len, 0] + UTF-8 bytes + 8-byte pad
                        static_data.extend_from_slice(&i32::MAX.to_le_bytes());
                        static_data.extend_from_slice(&TAG_STRING.to_le_bytes());
                        let bytes = text.as_bytes();
                        static_data.extend_from_slice(&(bytes.len() as i32).to_le_bytes());
                        static_data.extend_from_slice(&0i32.to_le_bytes());
                        static_data.extend_from_slice(bytes);
                        while !static_data.len().is_multiple_of(8) {
                            static_data.push(0);
                        }
                    }
                    SsaInst::BigIntLit { neg, words, .. } => {
                        let mut trimmed = words.clone();
                        while let Some(&0) = trimmed.last() {
                            trimmed.pop();
                        }
                        if small_int_imm_encoding(*neg, &trimmed).is_none() {
                            let key = (*neg, trimmed.clone());
                            if let std::collections::btree_map::Entry::Vacant(e) =
                                bigint_addrs.entry(key)
                            {
                                let addr = DATA_BASE + static_data.len() as i32;
                                e.insert(addr);
                                let hdr = (trimmed.len() as u32) | (u32::from(*neg) << 31);
                                static_data.extend_from_slice(&i32::MAX.to_le_bytes());
                                static_data.extend_from_slice(&TAG_BIGINT.to_le_bytes());
                                static_data.extend_from_slice(&hdr.to_le_bytes());
                                static_data.extend_from_slice(&0u32.to_le_bytes());
                                for w in trimmed {
                                    static_data.extend_from_slice(&w.to_le_bytes());
                                }
                            }
                        }
                    }
                    SsaInst::MakeClosure {
                        func: target,
                        captures,
                        ..
                    } if captures.is_empty()
                        && !immortal_closure_targets.contains(target.as_str())
                        && !closure_addrs.contains_key(target) =>
                    {
                        if let Some(id) = fn_syms.get(target) {
                            let meta = fn_meta[id.as_usize()];
                            if let Some(fn_id) = meta.adapter_idx {
                                let addr = DATA_BASE + static_data.len() as i32;
                                closure_addrs.insert(target, addr);
                                let step_id =
                                    if target.starts_with("__tramp_k_") && meta.step_id >= 0 {
                                        meta.step_id | 0x4000_0000
                                    } else {
                                        meta.step_id
                                    };
                                static_data.extend_from_slice(&i32::MAX.to_le_bytes());
                                static_data.extend_from_slice(&TAG_CLOSURE.to_le_bytes());
                                static_data.extend_from_slice(&0u32.to_le_bytes());
                                static_data.extend_from_slice(&(meta.arity as u32).to_le_bytes());
                                static_data.extend_from_slice(&fn_id.to_le_bytes());
                                static_data.extend_from_slice(&step_id.to_le_bytes());
                                static_data.extend_from_slice(&0u64.to_le_bytes()); // pad header to 32 bytes
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let uncaught_report =
        (flavor == WasmFlavor::WasiP1 && has_exceptions).then(|| UncaughtReport {
            gl_error,
            iov: push_static_iov(&mut static_data, UNCAUGHT_EXCEPTION_MESSAGE.as_bytes()),
        });
    while !static_data.len().is_multiple_of(8) {
        static_data.push(0);
    }
    // CAF cells (ADR 0162): immortal thunk cells. Single-threaded output initializes them in
    // the data segment; multi-threaded output places them after the data segment, zeroed, and
    // initializes them on first reference so a later instance does not rewrite them (ADR 0168).
    let mut caf_cells: Vec<(String, WasmCafCell)> = Vec::new();
    for (caf, origin, entry) in &caf_entry_names {
        let table_idx = fn_syms
            .get(entry)
            .and_then(|id| fn_meta[id.as_usize()].thunk_table_idx)
            .ok_or_else(|| LowerError::new(format!("missing CAF entry table index for '{caf}'")))?;
        let addr = DATA_BASE + static_data.len() as i32;
        let mut init = [0u8; 32];
        init[0..4].copy_from_slice(&i32::MAX.to_le_bytes());
        init[4..8].copy_from_slice(&TAG_THUNK.to_le_bytes());
        init[8..12].copy_from_slice(&THUNK_STATE_UNFORCED.to_le_bytes());
        init[12..16].copy_from_slice(&0x8000_0000_u32.to_le_bytes());
        init[16..24].copy_from_slice(&i64::from(table_idx).to_le_bytes());
        if !is_mt {
            static_data.extend_from_slice(&init);
        }
        caf_cells.push((
            caf.clone(),
            WasmCafCell {
                addr,
                origin: *origin,
                init,
                lazy: is_mt,
            },
        ));
    }
    // Cyclic-thunk messages and iovecs for WASI P1 executables (ADR 0161).
    let cyclic_exe = if flavor == WasmFlavor::WasiP1 && has_thunks {
        let origin_iovs = program
            .origins
            .iter()
            .map(|o| push_static_iov(&mut static_data, o.cyclic_message.as_bytes()))
            .collect();
        let default_iov = push_static_iov(&mut static_data, DEFAULT_CYCLIC_MESSAGE.as_bytes());
        let nwritten = DATA_BASE + static_data.len() as i32;
        static_data.extend_from_slice(&[0u8; 8]);
        Some(WasmCyclicExe {
            fd_write: 0,
            proc_exit: 1,
            origin_iovs,
            default_iov,
            nwritten,
        })
    } else {
        None
    };
    let wasi_host_scratch = if wasi_host.len() > 0 {
        static_data.resize(static_data.len().next_multiple_of(8), 0);
        let addr = DATA_BASE + static_data.len() as i32;
        static_data.resize(static_data.len() + wasi_host.scratch_bytes(), 0);
        addr
    } else {
        0
    };
    // Runtime-failure messages and iovecs for WASI P1 executables (root ADR 0163).
    let runtime_fail_exe = if flavor == WasmFlavor::WasiP1 && has_runtime_fail {
        let iovs = runtime_failures
            .iter()
            .map(|&k| (k, push_static_iov(&mut static_data, k.message().as_bytes())))
            .collect();
        let nwritten = DATA_BASE + static_data.len() as i32;
        static_data.extend_from_slice(&[0u8; 8]);
        Some(WasmRuntimeFailExe {
            fd_write: 0,
            proc_exit: 1,
            iovs,
            nwritten,
        })
    } else {
        None
    };
    let thunk_keys: Vec<(i64, u32)> = program
        .thunk_origins
        .iter()
        .filter_map(|(name, o)| {
            let id = fn_syms.get(name)?;
            let idx = fn_meta[id.as_usize()].thunk_table_idx?;
            Some((i64::from(idx), o.0))
        })
        .collect();
    let freelist_base = DATA_BASE + static_data.len() as i32;
    if !is_mt {
        static_data.extend_from_slice(&[0u8; FREELIST_TABLE_BYTES as usize]);
    }
    let mut mt_meta_base = freelist_base + FREELIST_TABLE_BYTES;
    if let Some(size) = mimoid_ir::mssa::bounce_slot_bytes(program) {
        rt.bounce_slot = Some(mt_meta_base);
        static_data.extend(std::iter::repeat_n(0u8, size));
        mt_meta_base += size as i32;
    }
    let cycle_base = DATA_BASE + static_data.len() as i32;
    if has_candidates {
        static_data.extend_from_slice(&[0u8; CYCLE_DATA_BYTES]);
    }
    let mt_caf_base = mt_meta_base + 16;
    if is_mt {
        for (i, (_, cell)) in caf_cells.iter_mut().enumerate() {
            cell.addr = mt_caf_base + (i * CAF_CELL_BYTES) as i32;
        }
    }
    let heap_init = if is_mt {
        mt_caf_base + (caf_cells.len() * CAF_CELL_BYTES) as i32
    } else {
        DATA_BASE + static_data.len() as i32
    };
    let caf_addrs: SymMap<WasmCafCell> =
        caf_cells
            .iter()
            .fold(SymMap::new(), |mut map, (caf, cell)| {
                map.insert(caf, *cell);
                map
            });
    let caf_cells: Vec<WasmCafCell> = caf_cells.into_iter().map(|(_, cell)| cell).collect();
    let min_pages = (heap_init as u32).div_ceil(65536).max(1);
    let max_pages = opts
        .limits
        .heap_limit_bytes
        .map(|b| (b as u32).div_ceil(65536))
        .unwrap_or(1024)
        .max(min_pages.max(256));

    // Type table
    let mut types: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let ty_i32_to_i32 = intern_type(&mut types, vec![VALTYPE_I32], vec![VALTYPE_I32]);
    let ty_i64_to_i64 = intern_type(&mut types, vec![VALTYPE_I64], vec![VALTYPE_I64]);
    let ty_i64_i64_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_adapter = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_bounce_adapter = if !bounce_adapter_funcs.is_empty() {
        intern_type(&mut types, vec![VALTYPE_I32], vec![VALTYPE_I64])
    } else {
        0
    };
    let ty_void = intern_type(&mut types, vec![], vec![]);
    let ty_empty_to_i32 = intern_type(&mut types, vec![], vec![VALTYPE_I32]);
    let ty_empty_to_i64 = intern_type(&mut types, vec![], vec![VALTYPE_I64]);
    let ty_i32_to_void = intern_type(&mut types, vec![VALTYPE_I32], vec![]);
    let ty_i64_to_void = intern_type(&mut types, vec![VALTYPE_I64], vec![]);
    let ty_i64_i32_i64_to_void = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I32, VALTYPE_I64],
        vec![],
    );
    let ty_i32_i64_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_i64_i64_i64_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I64, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_fd_write = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I32, VALTYPE_I32, VALTYPE_I32],
        vec![VALTYPE_I32],
    );
    let ty_write_flush = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I32, VALTYPE_I32, VALTYPE_I32],
        vec![],
    );

    let mut host_import_types = Vec::with_capacity(host_imports.len());
    for h in &host_imports {
        let mut params = vec![VALTYPE_I64; h.param_count];
        if h.metered && metering_active {
            params.push(VALTYPE_I32);
        }
        host_import_types.push(intern_type(&mut types, params, vec![VALTYPE_I64]));
    }

    let mut func_type_indices = vec![
        ty_i32_to_i32,     // $rt_alloc
        ty_i64_to_i64,     // $rt_drop_reuse
        ty_i64_i64_to_i64, // $rt_append
        ty_i64_i64_to_i64, // $rt_str_eq
        ty_i64_i64_to_i64, // $rt_apply1
        ty_i64_to_i64,     // $rt_list_length
        ty_i64_to_i64,     // $rt_list_reverse
        ty_i64_i64_to_i64, // $rt_list_range
        ty_i64_i64_to_i64, // $rt_apply1_step
        ty_i64_to_void,    // $rt_dup
        ty_i64_to_void,    // $rt_drop
    ];
    if extra_rt.reset_heap.is_some() {
        func_type_indices.push(ty_void);
    }
    if extra_rt.heap_in_use.is_some() {
        func_type_indices.push(ty_empty_to_i64);
    }
    if metering_active {
        func_type_indices.push(ty_i64_i32_i64_to_void); // set_limits
        func_type_indices.push(ty_empty_to_i64); // remaining_fuel
        func_type_indices.push(ty_empty_to_i32); // last_error
        func_type_indices.push(ty_i64_to_void); // consume_fuel
        func_type_indices.push(ty_i64_to_void); // enter_call
        func_type_indices.push(ty_void); // exit_call
    }
    if extra_rt.box_opaque.is_some() {
        func_type_indices.push(ty_i32_i64_to_i64);
    }
    if extra_rt.force.is_some() {
        func_type_indices.push(ty_i64_to_i64);
    }
    if extra_rt.thunk_id.is_some() {
        func_type_indices.push(ty_i64_to_i64);
    }
    if extra_rt.str_slice.is_some() {
        func_type_indices.push(ty_i64_to_i64); // char_to_str
        func_type_indices.push(ty_i64_to_i64); // int_to_str
        func_type_indices.push(ty_i64_i64_i64_to_i64); // str_slice
    }
    if extra_rt.ref_new.is_some() {
        func_type_indices.push(ty_i64_to_i64); // ref_new
        func_type_indices.push(ty_i64_to_i64); // ref_get
        func_type_indices.push(ty_i64_i64_to_i64); // ref_set
        func_type_indices.push(ty_i64_i64_to_i64); // array_new
        func_type_indices.push(ty_i64_i64_to_i64); // array_get
        func_type_indices.push(ty_i64_i64_i64_to_i64); // array_set
        func_type_indices.push(ty_i64_to_i64); // bytes_new
        func_type_indices.push(ty_i64_i64_i64_to_i64); // bytes_set
        let ty_i64_x5_to_i64 = intern_type(&mut types, vec![VALTYPE_I64; 5], vec![VALTYPE_I64]);
        func_type_indices.push(ty_i64_x5_to_i64); // bytes_copy
        func_type_indices.push(ty_i64_i64_i64_to_i64); // bytes_set_u32
        let ty_i64_x4_to_i64 = intern_type(&mut types, vec![VALTYPE_I64; 4], vec![VALTYPE_I64]);
        func_type_indices.push(ty_i64_x4_to_i64); // bytes_fill
    }
    if extra_rt.array_unshare.is_some() {
        func_type_indices.push(ty_i64_to_i64);
    }
    if extra_rt.exact.is_some() {
        func_type_indices.push(ty_i32_to_i32); // exact.alloc
        func_type_indices.push(ty_i64_to_i64); // exact.new
        func_type_indices.push(ty_i64_i64_i64_to_i64); // exact.finish
        func_type_indices.push(ty_i64_i64_to_i64); // exact.to_str
        func_type_indices.push(ty_i64_i64_to_i64); // exact.umulh
    }
    if extra_rt.runtime_fail.is_some() {
        func_type_indices.push(ty_i32_to_void); // runtime_fail (root ADR 0170)
    }
    if extra_rt.cyclic_report.is_some() {
        func_type_indices.push(ty_i32_to_void); // cyclic_report (ADR 0161)
    }
    if extra_rt.last_error_lib.is_some() {
        func_type_indices.push(ty_empty_to_i32); // last_error (ADR 0161)
    }
    if extra_rt.last_error_origin.is_some() {
        func_type_indices.push(ty_empty_to_i32); // last_error_origin (ADR 0161)
    }
    // The functions of ADR 0209.
    if extra_rt.collect_cycles.is_some() {
        func_type_indices.push(ty_void);
    }
    if extra_rt.cycle.is_some() {
        func_type_indices.push(ty_i64_to_void); // new
        func_type_indices.push(ty_i64_to_void); // unlink
        func_type_indices.push(ty_i64_to_i64); // blocks_new
        let ty_i64_i64_to_void = intern_type(&mut types, vec![VALTYPE_I64, VALTYPE_I64], vec![]);
        func_type_indices.push(ty_i64_i64_to_void); // blocks_free
        func_type_indices.push(ty_i64_to_void); // free_cell
    }
    if extra_rt.cycle_state.is_some() {
        func_type_indices.push(ty_empty_to_i32);
    }
    for func in &program.funcs {
        let params = vec![VALTYPE_I64; func.params.len()];
        func_type_indices.push(intern_type(&mut types, params, vec![VALTYPE_I64]));
    }
    for _ in &adapter_funcs {
        func_type_indices.push(ty_adapter);
    }
    for _ in &bounce_adapter_funcs {
        func_type_indices.push(ty_bounce_adapter);
    }
    // The same choice as in the native executables: `mimoid_entry`, whose value is the exit
    // code, before `main`, whose value is printed (ADR 0196).
    let entry_target = [("mimoid_entry", true), ("main", false)]
        .into_iter()
        .find(|(name, _)| {
            program
                .funcs
                .iter()
                .any(|f| f.name == *name && f.params.is_empty())
        })
        .and_then(|(name, is_exit_code)| {
            fn_syms.get(name).map(|id| EntryTarget {
                func: fn_meta[id.as_usize()].wasm_idx,
                is_exit_code,
            })
        });
    match flavor {
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => {}
        WasmFlavor::WasiP1 => {
            func_type_indices.push(ty_void);
            for h in wasi_host.specs() {
                let params = vec![VALTYPE_I64; h.param_count];
                func_type_indices.push(intern_type(&mut types, params, vec![VALTYPE_I64]));
            }
        }
        WasmFlavor::ComponentCore => func_type_indices.push(ty_empty_to_i32),
    }
    // Wrappers of the exported functions (ADR 0193) follow every other function; library
    // flavors have no entry function.
    let lib_wrapped: Vec<usize> = if gl_lib_depth.is_some() {
        program
            .funcs
            .iter()
            .enumerate()
            .filter(|(_, f)| f.is_pub || f.name == "main")
            .map(|(i, _)| i)
            .collect()
    } else {
        Vec::new()
    };
    let lib_wrapper_base = entry_fn_idx;
    for &i in &lib_wrapped {
        let params = vec![VALTYPE_I64; program.funcs[i].params.len()];
        func_type_indices.push(intern_type(&mut types, params, vec![VALTYPE_I64]));
    }

    let wasi_host_imports: Vec<(&str, u32)> = wasi_host
        .wasi_imports()
        .into_iter()
        .map(|(name, params)| {
            let params = if name == "clock_time_get" {
                vec![VALTYPE_I32, VALTYPE_I64, VALTYPE_I32]
            } else {
                vec![VALTYPE_I32; params]
            };
            let ty = intern_type(&mut types, params, vec![VALTYPE_I32]);
            (name, ty)
        })
        .collect();

    // Section 1: Type
    let mut sec_type = Vec::new();
    write_u32_leb(&mut sec_type, types.len() as u32);
    for (params, results) in &types {
        sec_type.push(0x60);
        write_u32_leb(&mut sec_type, params.len() as u32);
        sec_type.extend_from_slice(params);
        write_u32_leb(&mut sec_type, results.len() as u32);
        sec_type.extend_from_slice(results);
    }
    emit_section(&mut out, 1, &sec_type);

    // Section 2: Import (WASI + declared host_effects)
    let has_mem_import = matches!(flavor, WasmFlavor::ComponentCore | WasmFlavor::SharedImport);
    let total_imports =
        wasi_import_count as usize + host_imports.len() + usize::from(has_mem_import);
    if total_imports > 0 {
        let mut sec_imp = Vec::new();
        write_u32_leb(&mut sec_imp, total_imports as u32);
        match flavor {
            WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => {}
            WasmFlavor::WasiP1 => {
                write_import_func(
                    &mut sec_imp,
                    "wasi_snapshot_preview1",
                    "fd_write",
                    ty_fd_write,
                );
                write_import_func(
                    &mut sec_imp,
                    "wasi_snapshot_preview1",
                    "proc_exit",
                    ty_i32_to_void,
                );
                for &(name, ty) in &wasi_host_imports {
                    write_import_func(&mut sec_imp, "wasi_snapshot_preview1", name, ty);
                }
            }
            WasmFlavor::ComponentCore => {
                write_import_func(&mut sec_imp, "wasi_p2", "get_stdout", ty_empty_to_i32);
                write_import_func(&mut sec_imp, "wasi_p2", "write_flush", ty_write_flush);
                write_import_func(&mut sec_imp, "wasi_p2", "drop_stream", ty_i32_to_void);
            }
        }
        for (h, &ty_idx) in host_imports.iter().zip(host_import_types.iter()) {
            write_import_func(&mut sec_imp, &h.module, &h.name, ty_idx);
        }
        if has_mem_import {
            write_str(&mut sec_imp, "env");
            write_str(&mut sec_imp, "memory");
            sec_imp.push(0x02); // mem
            if is_mt {
                sec_imp.push(0x03); // min + max + shared
                write_u32_leb(&mut sec_imp, min_pages);
                write_u32_leb(&mut sec_imp, max_pages);
            } else {
                sec_imp.push(0x00); // min only
                write_u32_leb(&mut sec_imp, min_pages);
            }
        }
        emit_section(&mut out, 2, &sec_imp);
    }

    // Section 3: Function
    let mut sec_func = Vec::new();
    write_u32_leb(&mut sec_func, func_type_indices.len() as u32);
    for ty_idx in &func_type_indices {
        write_u32_leb(&mut sec_func, *ty_idx);
    }
    emit_section(&mut out, 3, &sec_func);

    // Section 4: Table (1 funcref table for closure adapters, bounce adapters, and single-cell thunks)
    let total_table_funcs =
        adapter_funcs.len() + bounce_adapter_funcs.len() + thunk_table_funcs.len();
    if total_table_funcs > 0 {
        let mut sec_table = Vec::new();
        write_u32_leb(&mut sec_table, 1);
        sec_table.push(0x70); // funcref
        sec_table.push(0x00); // min only
        write_u32_leb(&mut sec_table, total_table_funcs as u32);
        emit_section(&mut out, 4, &sec_table);
    }

    // Section 5: Memory (local memory unless imported)
    if !has_mem_import {
        let mut sec_mem = Vec::new();
        write_u32_leb(&mut sec_mem, 1);
        if is_mt {
            sec_mem.push(0x03); // min + max + shared
            write_u32_leb(&mut sec_mem, min_pages);
            write_u32_leb(&mut sec_mem, max_pages);
        } else {
            sec_mem.push(0x00);
            write_u32_leb(&mut sec_mem, min_pages);
        }
        emit_section(&mut out, 5, &sec_mem);
    }

    // Section 6: Global ($heap_ptr + optional metering/exception/heap_in_use/local_sp/tid globals)
    let mut sec_global = Vec::new();
    let global_count = (if needs_heap_check { 7 } else { 1 })
        + if has_exceptions { 2 } else { 0 }
        + u32::from(gl_heap_in_use.is_some())
        + u32::from(gl_local_sp.is_some())
        + u32::from(gl_tid.is_some())
        + if cont_globals.is_some() { 5 } else { 0 }
        + u32::from(gl_error_extra.is_some())
        + u32::from(gl_error_origin.is_some())
        + u32::from(gl_lib_depth.is_some());
    if needs_heap_check {
        write_u32_leb(&mut sec_global, global_count);
        // 0: $heap_ptr (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, heap_init);
        sec_global.push(0x0B);
        // 1: $fuel (mut i64)
        sec_global.push(VALTYPE_I64);
        sec_global.push(0x01);
        sec_global.push(0x42);
        write_i64_leb(&mut sec_global, opts.limits.default_step_limit);
        sec_global.push(0x0B);
        // 2: $depth (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // 3: $depth_limit (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, opts.limits.default_depth_limit as i32);
        sec_global.push(0x0B);
        // 4: $heap_limit (mut i64)
        sec_global.push(VALTYPE_I64);
        sec_global.push(0x01);
        sec_global.push(0x42);
        write_i64_leb(
            &mut sec_global,
            opts.limits.heap_limit_bytes.unwrap_or(0) as i64,
        );
        sec_global.push(0x0B);
        // 5: $error (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // 6: $heap_base (const i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x00);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, heap_init);
        sec_global.push(0x0B);
    } else {
        write_u32_leb(&mut sec_global, global_count);
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, heap_init);
        sec_global.push(0x0B);
    }
    if has_exceptions {
        // $exc_active (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // $exc_val (mut i64)
        sec_global.push(VALTYPE_I64);
        sec_global.push(0x01);
        sec_global.push(0x42);
        write_i64_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
    }
    if gl_heap_in_use.is_some() {
        // $heap_in_use (mut i64)
        sec_global.push(VALTYPE_I64);
        sec_global.push(0x01);
        sec_global.push(0x42);
        write_i64_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
    }
    if gl_local_sp.is_some() {
        // $local_sp (mut i32), starts at 16 (non-null, 8-byte aligned, < DATA_BASE)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 16);
        sec_global.push(0x0B);
    }
    if gl_tid.is_some() {
        // $tid (mut i32), lazily initialized per thread/instance
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
    }
    if cont_globals.is_some() {
        // $yield_child (mut i64)
        sec_global.push(VALTYPE_I64);
        sec_global.push(0x01);
        sec_global.push(0x42);
        write_i64_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // $yield_cont (mut i64): table_idx + 1, 0 = none
        sec_global.push(VALTYPE_I64);
        sec_global.push(0x01);
        sec_global.push(0x42);
        write_i64_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // $cont_head (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // $cont_len (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
        // $cont_free (mut i32)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
    }
    if gl_error_extra.is_some() {
        // $error (mut i32) when metering globals are absent (ADR 0161)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
    }
    if gl_error_origin.is_some() {
        // $error_origin (mut i32), -1 when the last error has no origin (ADR 0161)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, -1);
        sec_global.push(0x0B);
    }
    if gl_lib_depth.is_some() {
        // $lib_call_depth (mut i32) (ADR 0193)
        sec_global.push(VALTYPE_I32);
        sec_global.push(0x01);
        sec_global.push(0x41);
        write_i32_leb(&mut sec_global, 0);
        sec_global.push(0x0B);
    }
    emit_section(&mut out, 6, &sec_global);

    // Section 7: Export
    let mut exports: Vec<(String, u8, u32)> = Vec::new();
    if !has_mem_import {
        exports.push(("memory".to_owned(), 0x02, 0));
    }
    match flavor {
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => {}
        WasmFlavor::WasiP1 => exports.push(("_start".to_owned(), 0x00, entry_fn_idx)),
        WasmFlavor::ComponentCore => {
            exports.push(("wasi:cli/run@0.2.0#run".to_owned(), 0x00, entry_fn_idx));
        }
    }
    if lib_mode {
        exports.push(("__mimoid_alloc".to_owned(), 0x00, rt.alloc));
        exports.push(("__mimoid_dup".to_owned(), 0x00, rt.dup));
        exports.push(("__mimoid_drop".to_owned(), 0x00, rt.drop));
        if let Some(rh) = extra_rt.reset_heap {
            exports.push(("__mimoid_reset_heap".to_owned(), 0x00, rh));
        }
        if let Some(hu) = extra_rt.heap_in_use {
            exports.push(("__mimoid_heap_in_use".to_owned(), 0x00, hu));
        }
        if let Some(cc) = extra_rt.collect_cycles {
            exports.push(("__mimoid_collect_cycles".to_owned(), 0x00, cc));
        }
    }
    if let Some(cs) = extra_rt.cycle_state {
        exports.push(("__mimoid_test_cycle_state".to_owned(), 0x00, cs));
    }
    if metering_active {
        if let Some(sl) = extra_rt.set_limits {
            exports.push(("__mimoid_set_limits".to_owned(), 0x00, sl));
        }
        if let Some(rf) = extra_rt.remaining_fuel {
            exports.push(("__mimoid_remaining_fuel".to_owned(), 0x00, rf));
        }
        if let Some(le) = extra_rt.last_error {
            exports.push(("__mimoid_last_error".to_owned(), 0x00, le));
        }
    }
    if let Some(le) = extra_rt.last_error_lib {
        exports.push(("__mimoid_last_error".to_owned(), 0x00, le));
    }
    if let Some(leo) = extra_rt.last_error_origin {
        exports.push(("__mimoid_last_error_origin".to_owned(), 0x00, leo));
    }
    for (i, func) in program.funcs.iter().enumerate() {
        if func.is_pub || func.name == "main" {
            let idx = match lib_wrapped.iter().position(|&w| w == i) {
                Some(k) => lib_wrapper_base + k as u32,
                None => user_fn_base + i as u32,
            };
            exports.push((func.name.clone(), 0x00, idx));
        }
    }
    let mut sec_export = Vec::new();
    write_u32_leb(&mut sec_export, exports.len() as u32);
    for (name, kind, idx) in exports {
        write_u32_leb(&mut sec_export, name.len() as u32);
        sec_export.extend_from_slice(name.as_bytes());
        sec_export.push(kind);
        write_u32_leb(&mut sec_export, idx);
    }
    emit_section(&mut out, 7, &sec_export);

    // Section 9: Element (populate funcref table with closure and bounce adapters)
    if total_table_funcs > 0 {
        let mut sec_elem = Vec::new();
        write_u32_leb(&mut sec_elem, 1);
        write_u32_leb(&mut sec_elem, 0); // active segment, table 0
        sec_elem.push(0x41);
        write_i32_leb(&mut sec_elem, 0);
        sec_elem.push(0x0B);
        write_u32_leb(&mut sec_elem, total_table_funcs as u32);
        for idx in 0..adapter_funcs.len() {
            write_u32_leb(&mut sec_elem, adapter_base + idx as u32);
        }
        for idx in 0..bounce_adapter_funcs.len() {
            write_u32_leb(&mut sec_elem, bounce_adapter_base + idx as u32);
        }
        for &wasm_idx in &thunk_table_funcs {
            write_u32_leb(&mut sec_elem, wasm_idx);
        }
        emit_section(&mut out, 9, &sec_elem);
    }

    // Section 10: Code
    let has_entry = !matches!(
        flavor,
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport
    );
    let mt_meta_opt = if is_mt { Some(mt_meta_base) } else { None };
    let alloc_body = |on_failure: OnAllocFailure| {
        if is_mt {
            build_rt_alloc_mt(
                metering_active,
                freelist_base,
                mt_meta_base,
                heap_init,
                gl_heap_in_use.is_some(),
                on_failure,
            )
        } else {
            build_rt_alloc_impl(
                needs_heap_check && metering_active,
                freelist_base,
                gl_heap_in_use,
                on_failure,
            )
        }
    };
    let mut helpers: Vec<Vec<u8>> = vec![
        alloc_body(OnAllocFailure::Trap),
        build_rt_drop_reuse(mt_meta_opt, has_candidates),
        build_rt_append(rt),
        build_rt_str_eq(),
        build_rt_apply1(!adapter_funcs.is_empty(), ty_adapter, rt, extra_rt.force),
        build_rt_list_length(),
        build_rt_list_reverse(rt),
        if let Some(consume_fn) = extra_rt.consume_fuel {
            build_rt_list_range_precheck(rt.alloc, consume_fn)
        } else {
            build_rt_list_range(rt)
        },
        build_rt_apply1_step(
            !adapter_funcs.is_empty(),
            !bounce_adapter_funcs.is_empty(),
            ty_adapter,
            rt,
            extra_rt.force,
        ),
        build_rt_dup(heap_init, mt_meta_opt, has_candidates),
        build_rt_drop(
            heap_init,
            freelist_base,
            gl_heap_in_use,
            mt_meta_opt,
            cycle_settings.zip(extra_rt.cycle),
        ),
    ];
    if extra_rt.reset_heap.is_some() {
        let reset = build_rt_reset_heap(
            heap_init,
            freelist_base,
            needs_heap_check,
            gl_heap_in_use,
            cont_globals.map(|g| {
                (
                    g.yield_child,
                    g.yield_cont,
                    g.cont_head,
                    g.cont_len,
                    g.cont_free,
                )
            }),
        );
        // The last guard against an exception flag left behind (ADR 0193).
        let reset = match (exc_active_gl, exc_val_gl) {
            (Some(ea), Some(ev)) => append_before_end(reset, &exc_reset_instrs(ea, ev)),
            _ => reset,
        };
        let reset = if has_candidates {
            append_before_end(reset, &cycles::reset_instrs(cycle_base))
        } else {
            reset
        };
        helpers.push(match gl_error_origin {
            Some(g) => {
                let mut extra = Vec::new();
                if let Some(e) = gl_error_extra {
                    extra.extend_from_slice(&[0x41, 0x00, 0x24]);
                    write_u32_leb(&mut extra, e);
                }
                extra.extend_from_slice(&cyclic_reset_instrs(g, &caf_cells));
                append_before_end(reset, &extra)
            }
            None => reset,
        });
    }
    if extra_rt.heap_in_use.is_some()
        && let Some(g) = gl_heap_in_use
    {
        if is_mt {
            helpers.push(build_rt_heap_in_use_mt(mt_meta_base));
        } else {
            helpers.push(build_rt_heap_in_use(g));
        }
    }
    if let Some(consume_fn) = extra_rt.consume_fuel {
        helpers.push(match gl_error_origin {
            Some(g) => append_before_end(build_rt_set_limits(), &cyclic_reset_instrs(g, &[])),
            None => build_rt_set_limits(),
        });
        helpers.push(build_rt_remaining_fuel());
        helpers.push(build_rt_last_error());
        helpers.push(build_rt_consume_fuel());
        helpers.push(build_rt_enter_call(consume_fn));
        helpers.push(build_rt_exit_call());
    }
    if extra_rt.box_opaque.is_some() {
        helpers.push(build_rt_box_opaque(rt.alloc));
    }
    if let Some(force_fn_idx) = extra_rt.force {
        helpers.push(build_rt_force(
            rt,
            force_fn_idx,
            ty_i64_to_i64,
            ty_i64_i64_to_i64,
            !thunk_table_funcs.is_empty(),
            thunk_id_table_idx,
            gl_error,
            extra_rt
                .cyclic_report
                .expect("cyclic report helper allocated with force"),
            force_trap,
            exc_active_gl,
            mt_meta_opt,
            gl_tid,
            cont_globals,
        ));
    }
    if extra_rt.thunk_id.is_some() {
        helpers.push(build_rt_thunk_id(rt.dup));
    }
    if extra_rt.str_slice.is_some() {
        helpers.push(build_rt_char_to_str(rt));
        helpers.push(build_rt_int_to_str(rt));
        helpers.push(build_rt_str_slice(rt));
    }
    if extra_rt.ref_new.is_some() {
        let new_candidate = extra_rt
            .cycle
            .filter(|_| opts.counts_mutable_cells())
            .map(|c| c.new);
        helpers.push(build_rt_ref_new(rt, new_candidate));
        helpers.push(build_rt_ref_get(rt));
        helpers.push(build_rt_ref_set(rt));
        helpers.push(build_rt_array_new(rt, new_candidate));
        helpers.push(build_rt_array_get(rt));
        helpers.push(build_rt_array_set(rt));
        helpers.push(build_rt_bytes_new(rt));
        helpers.push(build_rt_bytes_set());
        helpers.push(build_rt_bytes_copy());
        helpers.push(build_rt_bytes_set_u32());
        helpers.push(build_rt_bytes_fill());
    }
    if extra_rt.array_unshare.is_some() {
        let array_new = extra_rt
            .array_new
            .expect("allocated with the mutable operations");
        helpers.push(build_rt_array_unshare(rt, array_new, is_mt));
    }
    if let Some(exact) = extra_rt.exact {
        helpers.push(alloc_body(OnAllocFailure::ReturnNull));
        helpers.push(build_rt_exact_new(exact.alloc));
        helpers.push(build_rt_exact_finish());
        helpers.push(build_rt_exact_to_str());
        helpers.push(build_rt_exact_umulh());
    }
    if extra_rt.runtime_fail.is_some() {
        helpers.push(build_rt_runtime_fail(gl_error, runtime_fail_exe.as_ref()));
    }
    if extra_rt.cyclic_report.is_some() {
        helpers.push(build_rt_cyclic_report(&WasmCyclicReport {
            gl_error: gl_error.expect("error global allocated with thunks"),
            gl_error_origin: gl_error_origin.expect("error origin global allocated with thunks"),
            caf_cells: &caf_cells,
            thunk_keys: &thunk_keys,
            exe: cyclic_exe,
        }));
    }
    if extra_rt.last_error_lib.is_some() {
        helpers.push(build_rt_global_get_i32(
            gl_error.expect("error global allocated in library mode"),
        ));
    }
    if extra_rt.last_error_origin.is_some() {
        helpers.push(build_rt_global_get_i32(
            gl_error_origin.expect("error origin global allocated in library mode"),
        ));
    }
    if let (Some(fns), Some(settings), Some(in_use)) =
        (extra_rt.cycle, cycle_settings, gl_heap_in_use)
    {
        // Static cells lie below the heap, and other words can lie above 4 GiB.
        let cells = CellRange {
            first: i64::from(heap_init) + 8,
            end: Some(1 << 32),
        };
        let collect = collect_routine(&settings, cells);
        let new = new_candidate_routine(&settings);
        helpers.push(cycles::build_routine(
            &collect, 0, fns, rt.drop, in_use, cycle_base,
        ));
        helpers.push(cycles::build_routine(
            &new, 1, fns, rt.drop, in_use, cycle_base,
        ));
        let unlink = unlink_candidate_routine();
        helpers.push(cycles::build_routine(
            &unlink, 1, fns, rt.drop, in_use, cycle_base,
        ));
        helpers.push(cycles::build_blocks_new(cycle_base, metering_active));
        helpers.push(cycles::build_blocks_free(cycle_base));
        helpers.push(build_rt_free_cell(freelist_base, gl_heap_in_use));
        if extra_rt.cycle_state.is_some() {
            helpers.push(cycles::build_state_address(cycle_base));
        }
    } else if extra_rt.collect_cycles.is_some() {
        // No candidate, no cycle: the public function has nothing to do.
        helpers.push(vec![0x00, 0x0B]);
    }

    let total_funcs = helpers.len()
        + program.funcs.len()
        + adapter_funcs.len()
        + bounce_adapter_funcs.len()
        + usize::from(has_entry)
        + wasi_host.len()
        + lib_wrapped.len();
    let mut sec_code = Vec::new();
    write_u32_leb(&mut sec_code, total_funcs as u32);
    for h in helpers {
        write_u32_leb(&mut sec_code, h.len() as u32);
        sec_code.extend_from_slice(&h);
    }

    let fn_lookup = WasmFuncLookup {
        syms: fn_syms,
        meta: fn_meta,
    };

    let mod_env = WasmEmitEnv {
        direct_control_flow: opts.optimize && !metering_active,
        is_mt,
        fn_lookup: &fn_lookup,
        string_addrs: &string_addrs,
        bigint_addrs: &bigint_addrs,
        closure_addrs: &closure_addrs,
        caf_addrs: &caf_addrs,
        host_import_indices: &host_import_indices,
        opaque_type_ids: &opaque_type_ids,
        default_host_module: &opts.host_import_module,
        rt,
        extra_rt,
        ty_bounce_adapter,
        tail_mode,
        metering_active,
        trap_on_error,
        exc_active_gl,
        exc_val_gl,
        gl_local_sp,
        cont_globals,
        heap_init,
    };

    for func in &program.funcs {
        let body = build_ssa_func_body(func, &mod_env)?;
        write_u32_leb(&mut sec_code, body.len() as u32);
        sec_code.extend_from_slice(&body);
    }

    for func in &adapter_funcs {
        let target_idx = fn_lookup.get(&func.name).expect("adapter target").wasm_idx;
        let body = build_closure_adapter(target_idx, func.params.len());
        write_u32_leb(&mut sec_code, body.len() as u32);
        sec_code.extend_from_slice(&body);
    }
    for func in &bounce_adapter_funcs {
        let target_idx = fn_lookup
            .get(&func.name)
            .expect("bounce adapter target")
            .wasm_idx;
        let body = build_bounce_adapter(target_idx, func.params.len());
        write_u32_leb(&mut sec_code, body.len() as u32);
        sec_code.extend_from_slice(&body);
    }
    match flavor {
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => {}
        WasmFlavor::WasiP1 => {
            let body = build_wasip1_start(entry_target, exc_active_gl, uncaught_report);
            write_u32_leb(&mut sec_code, body.len() as u32);
            sec_code.extend_from_slice(&body);
            for body in wasi_host.bodies(0, 2, wasi_host_scratch) {
                write_u32_leb(&mut sec_code, body.len() as u32);
                sec_code.extend_from_slice(&body);
            }
        }
        WasmFlavor::ComponentCore => {
            let body = build_wasip2_run(entry_target, exc_active_gl);
            write_u32_leb(&mut sec_code, body.len() as u32);
            sec_code.extend_from_slice(&body);
        }
    }
    if let Some(depth) = gl_lib_depth {
        debug_assert!(!has_entry, "library flavors have no entry function");
        let globals = LibExitGlobals {
            depth,
            exc_active: exc_active_gl.expect("exception globals with exceptions"),
            exc_val: exc_val_gl.expect("exception globals with exceptions"),
            error: gl_error.expect("error global in library mode"),
        };
        for &i in &lib_wrapped {
            let body = build_lib_exit_wrapper(
                program.funcs[i].params.len() as u32,
                user_fn_base + i as u32,
                rt.drop,
                &globals,
            );
            write_u32_leb(&mut sec_code, body.len() as u32);
            sec_code.extend_from_slice(&body);
        }
    }
    emit_section(&mut out, 10, &sec_code);

    // Section 11: Data
    if !static_data.is_empty() {
        let mut sec_data = Vec::new();
        write_u32_leb(&mut sec_data, 1);
        sec_data.push(0x00); // active segment, memory 0
        sec_data.push(0x41);
        write_i32_leb(&mut sec_data, DATA_BASE);
        sec_data.push(0x0B);
        write_u32_leb(&mut sec_data, static_data.len() as u32);
        sec_data.extend_from_slice(&static_data);
        emit_section(&mut out, 11, &sec_data);
    }

    // Section 0: Custom section "mimoid.abi.v1" in library mode
    if lib_mode && let Some(abi_manifest) = abi {
        let mut sec_custom = Vec::new();
        write_str(&mut sec_custom, "mimoid.abi.v1");
        sec_custom.extend_from_slice(&abi_manifest.to_custom_section_bytes());
        emit_section(&mut out, 0, &sec_custom);
    }

    if opts.wasm_stack == WasmStackMode::Heap {
        opts.check_wasm_stack().map_err(LowerError::new)?;
        let env = SuspendEnv {
            alloc: rt.alloc,
            drop: rt.drop,
            fuel_global: metering_active.then_some(GL_FUEL),
            collection: extra_rt
                .cycle
                .map(|c| {
                    vec![
                        c.new,
                        c.unlink,
                        c.collect,
                        c.blocks_new,
                        c.blocks_free,
                        c.free_cell,
                    ]
                })
                .unwrap_or_default(),
            settings: opts.wasm_suspend,
        };
        out = suspend_on_heap(&out, &env)
            .map_err(|e| LowerError::new(format!("--wasm-stack heap: {e} (ADR 0301)")))?;
    }
    Ok((out, min_pages))
}

pub(super) fn small_int_imm_encoding(neg: bool, trimmed_words: &[u64]) -> Option<i64> {
    if trimmed_words.is_empty() {
        return Some(1);
    }
    if trimmed_words.len() == 1 {
        let w = trimmed_words[0];
        if !neg && w <= 0x3FFF_FFFF_FFFF_FFFF {
            return Some(((w as i64) << 1) | 1);
        }
        if neg && w <= 0x4000_0000_0000_0000 {
            let signed = if w == 0x4000_0000_0000_0000 {
                -(1i64 << 62)
            } else {
                -(w as i64)
            };
            return Some((signed << 1) | 1);
        }
    }
    None
}

pub(super) fn intern_type(
    types: &mut Vec<(Vec<u8>, Vec<u8>)>,
    params: Vec<u8>,
    results: Vec<u8>,
) -> u32 {
    if let Some(pos) = types
        .iter()
        .position(|(p, r)| p == &params && r == &results)
    {
        return pos as u32;
    }
    let idx = types.len() as u32;
    types.push((params, results));
    idx
}

pub(crate) fn emit_section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
    out.push(id);
    write_u32_leb(out, payload.len() as u32);
    out.extend_from_slice(payload);
}

pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u32_leb(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

pub(super) fn write_import_func(out: &mut Vec<u8>, module: &str, name: &str, ty_idx: u32) {
    write_str(out, module);
    write_str(out, name);
    out.push(0x00); // func
    write_u32_leb(out, ty_idx);
}

pub(crate) fn write_u32_leb(out: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

pub(crate) fn write_i32_leb(out: &mut Vec<u8>, mut val: i32) {
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

pub(crate) fn write_i64_leb(out: &mut Vec<u8>, mut val: i64) {
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}
