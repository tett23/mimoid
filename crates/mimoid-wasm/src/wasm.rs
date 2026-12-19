use crate::wasm_embed::{
    ERR_CYCLIC_THUNK, GL_ERROR, HostImportSpec, SCRATCH_HOST_COST_ADDR, SCRATCH_RESERVED_BYTES,
    build_rt_alloc_checked, build_rt_alloc_impl, build_rt_alloc_mt, build_rt_box_opaque,
    build_rt_cmp_mag, build_rt_consume_fuel, build_rt_enter_call, build_rt_exact_arith,
    build_rt_exact_cmp, build_rt_exact_neg, build_rt_exact_pack, build_rt_exact_unpack,
    build_rt_exit_call, build_rt_heap_in_use, build_rt_heap_in_use_mt, build_rt_last_error,
    build_rt_list_range_precheck, build_rt_remaining_fuel, build_rt_reset_heap,
    build_rt_set_limits, emit_wasm_spin_lock, emit_wasm_spin_unlock, push_atomic_load_i32,
    push_atomic_notify, push_atomic_rmw_add_i32, push_atomic_rmw_cmpxchg_i32,
    push_atomic_rmw_sub_i32, push_atomic_store_i32, push_atomic_wait32,
};
pub use mimoid_ir::TailCallMode;
use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{LowerError, PrimOp};
use mimoid_ir::mssa::{
    BlockId, ConcurrencyMode, SimdBinOpKind, SimdElem, SimdReduceKind, SimdWidth, SsaFunc, SsaInst,
    SsaProgram, SsaTerm, TAG_BIGINT, TAG_BOXED_F64, TAG_BOXED_I64, TAG_HOST_OPAQUE, TAG_THUNK,
    TAG_TRAMP_DONE, TAG_TRAMP_MORE, THUNK_STATE_BLACKHOLE, THUNK_STATE_EVALUATED,
    THUNK_STATE_EVALUATING, THUNK_STATE_UNFORCED, VReg, program_has_exceptions,
    program_has_mut_ops,
};
use mimoid_ir::profiler::{WasmFuncSize, WasmSectionSize, WasmSizeSummary};
use mimoid_ir::sym::{RefSymTable, SymMap};
use mimoid_ir::{AbiManifest, CompileOptions, MeteringMode, TargetTriple, TrapMode};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const VALTYPE_I32: u8 = 0x7F;
pub(crate) const VALTYPE_I64: u8 = 0x7E;
pub(crate) const VALTYPE_V128: u8 = 0x7B;
pub(crate) const BLOCKTYPE_EMPTY: u8 = 0x40;
const TAG_STRING: i32 = 0x5354_5200_u32 as i32; // "STR\0"
const TAG_CLOSURE: i32 = 0x434C_4F53_u32 as i32; // "CLOS"
const TAG_MUTREF: i32 = 0x4D52_4546_u32 as i32; // "MREF"
const TAG_MUTARRAY: i32 = 0x4D41_5252_u32 as i32; // "MARR"
const TAG_BYTEARRAY: i32 = 0x4241_5252_u32 as i32; // "BARR"

pub(crate) const DATA_BASE: i32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasmFlavor {
    UnknownUnknown,
    SharedImport,
    WasiP1,
    ComponentCore,
}

#[derive(Debug, Clone, Copy)]
struct RtFns {
    alloc: u32,
    drop_reuse: u32,
    append: u32,
    str_eq: u32,
    apply1: u32,
    list_length: u32,
    list_reverse: u32,
    list_range: u32,
    apply1_step: u32,
    dup: u32,
    drop: u32,
}

impl RtFns {
    const fn with_base(base: u32) -> Self {
        Self {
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

#[derive(Debug, Clone, Copy, Default)]
struct ExtraRtFns {
    reset_heap: Option<u32>,
    heap_in_use: Option<u32>,
    set_limits: Option<u32>,
    remaining_fuel: Option<u32>,
    last_error: Option<u32>,
    consume_fuel: Option<u32>,
    enter_call: Option<u32>,
    exit_call: Option<u32>,
    box_opaque: Option<u32>,
    force: Option<u32>,
    char_to_str: Option<u32>,
    int_to_str: Option<u32>,
    str_slice: Option<u32>,
    exact_unpack: Option<u32>,
    exact_pack: Option<u32>,
    exact_cmp_mag: Option<u32>,
    exact_cmp: Option<u32>,
    exact_neg: Option<u32>,
    exact_arith: Option<u32>,
    ref_new: Option<u32>,
    ref_get: Option<u32>,
    ref_set: Option<u32>,
    array_new: Option<u32>,
    array_get: Option<u32>,
    array_set: Option<u32>,
    bytes_new: Option<u32>,
    bytes_set: Option<u32>,
    bytes_copy: Option<u32>,
    bytes_set_u32: Option<u32>,
    bytes_fill: Option<u32>,
}

const RT_HELPER_COUNT: u32 = 11;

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
    emit_component_core_with_imports(program, tail_mode, None)
}

pub(crate) fn emit_component_core_with_imports(
    program: &SsaProgram,
    tail_mode: TailCallMode,
    host_imports: Option<WasmHostImportCollection>,
) -> Result<(Vec<u8>, u32), LowerError> {
    let opts = CompileOptions {
        tail_call_mode: tail_mode,
        target: TargetTriple::Wasm32Wasip2,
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
        imports: host_imports,
        relative_indices: host_import_rel,
        opaque_type_ids,
    } = host_imports
        .unwrap_or_else(|| collect_wasm_host_imports(program, &opts.host_import_module));
    let wasi_import_count: u32 = match flavor {
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => 0,
        WasmFlavor::WasiP1 => 2,
        WasmFlavor::ComponentCore => 3,
    };
    let mut host_import_indices: BTreeMap<(String, String), u32> = BTreeMap::new();
    for (k, rel) in &host_import_rel {
        host_import_indices.insert(k.clone(), wasi_import_count + *rel);
    }
    let import_func_count = wasi_import_count + host_imports.len() as u32;
    let rt = RtFns::with_base(import_func_count);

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
    let needs_scratch =
        needs_exact_helpers || (metering_active && host_imports.iter().any(|h| h.metered));
    let has_thunks = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::AllocThunk { .. } | SsaInst::Force { .. }))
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
    let base_after_heap = if needs_heap_check { 7 } else { 1 };
    let (exc_active_gl, exc_val_gl) = if has_exceptions {
        (Some(base_after_heap), Some(base_after_heap + 1))
    } else {
        (None, None)
    };
    let gl_heap_in_use = if lib_mode {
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
    if has_thunks {
        extra_rt.force = Some(alloc_extra());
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
    if needs_exact_helpers {
        extra_rt.exact_unpack = Some(alloc_extra());
        extra_rt.exact_pack = Some(alloc_extra());
        extra_rt.exact_cmp_mag = Some(alloc_extra());
        extra_rt.exact_cmp = Some(alloc_extra());
        extra_rt.exact_neg = Some(alloc_extra());
        extra_rt.exact_arith = Some(alloc_extra());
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
                    SsaInst::AllocThunk { func: target, .. } => {
                        thunk_target_names.insert(target.as_str());
                    }
                    _ => {}
                }
            }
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
    while !static_data.len().is_multiple_of(8) {
        static_data.push(0);
    }
    let freelist_base = DATA_BASE + static_data.len() as i32;
    if !is_mt {
        static_data.extend_from_slice(&[0u8; 32]);
    }
    let mt_meta_base = freelist_base + 32;
    let heap_init = mt_meta_base + if is_mt { 16 } else { 0 };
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
    let ty_i64_i32_to_i32 = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I32],
        vec![VALTYPE_I32],
    );
    let ty_i32_i32_i32_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I32, VALTYPE_I32],
        vec![VALTYPE_I64],
    );
    let ty_i32_x4_to_i32 = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I32, VALTYPE_I32, VALTYPE_I32],
        vec![VALTYPE_I32],
    );
    let ty_i64_i64_i64_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I64, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_i64_i64_i32_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I64, VALTYPE_I32],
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
    if extra_rt.exact_arith.is_some() {
        func_type_indices.push(ty_i64_i32_to_i32); // exact_unpack
        func_type_indices.push(ty_i32_i32_i32_to_i64); // exact_pack
        func_type_indices.push(ty_i32_x4_to_i32); // exact_cmp_mag
        func_type_indices.push(ty_i64_i64_to_i64); // exact_cmp
        func_type_indices.push(ty_i64_to_i64); // exact_neg
        func_type_indices.push(ty_i64_i64_i32_to_i64); // exact_arith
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
    let main_zero_arg = program
        .funcs
        .iter()
        .find(|f| f.name == "main" && f.params.is_empty())
        .and_then(|_| {
            fn_syms
                .get("main")
                .map(|id| fn_meta[id.as_usize()].wasm_idx)
        });
    match flavor {
        WasmFlavor::UnknownUnknown | WasmFlavor::SharedImport => {}
        WasmFlavor::WasiP1 => func_type_indices.push(ty_void),
        WasmFlavor::ComponentCore => func_type_indices.push(ty_empty_to_i32),
    }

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
        + u32::from(gl_tid.is_some());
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
    for (i, func) in program.funcs.iter().enumerate() {
        if func.is_pub || func.name == "main" {
            exports.push((func.name.clone(), 0x00, user_fn_base + i as u32));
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
    let alloc_cookie = extra_rt.ref_new.is_some() || extra_rt.force.is_some() || lib_mode;
    let mt_meta_opt = if is_mt { Some(mt_meta_base) } else { None };
    let mut helpers: Vec<Vec<u8>> = vec![
        if is_mt {
            build_rt_alloc_mt(
                metering_active,
                freelist_base,
                mt_meta_base,
                heap_init,
                gl_heap_in_use.is_some(),
            )
        } else if needs_heap_check {
            build_rt_alloc_checked(metering_active, freelist_base, gl_heap_in_use)
        } else {
            build_rt_alloc(freelist_base, gl_heap_in_use)
        },
        build_rt_drop_reuse(freelist_base, rt.drop, gl_heap_in_use, mt_meta_opt),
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
        build_rt_rc_adjust(
            true,
            heap_init,
            freelist_base,
            alloc_cookie,
            rt.drop,
            gl_heap_in_use,
            mt_meta_opt,
        ),
        build_rt_rc_adjust(
            false,
            heap_init,
            freelist_base,
            alloc_cookie,
            rt.drop,
            gl_heap_in_use,
            mt_meta_opt,
        ),
    ];
    if extra_rt.reset_heap.is_some() {
        helpers.push(build_rt_reset_heap(
            heap_init,
            freelist_base,
            needs_heap_check,
            gl_heap_in_use,
        ));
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
        helpers.push(build_rt_set_limits());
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
            !thunk_table_funcs.is_empty(),
            metering_active,
            !metering_active || opts.limits.trap_mode == TrapMode::WasmTrap,
            exc_active_gl,
            mt_meta_opt,
            gl_tid,
        ));
    }
    if extra_rt.str_slice.is_some() {
        helpers.push(build_rt_char_to_str(rt));
        helpers.push(build_rt_int_to_str(rt));
        helpers.push(build_rt_str_slice(rt));
    }
    if extra_rt.ref_new.is_some() {
        helpers.push(build_rt_ref_new(rt));
        helpers.push(build_rt_ref_get(rt));
        helpers.push(build_rt_ref_set(rt));
        helpers.push(build_rt_array_new(rt));
        helpers.push(build_rt_array_get(rt));
        helpers.push(build_rt_array_set(rt));
        helpers.push(build_rt_bytes_new(rt));
        helpers.push(build_rt_bytes_set());
        helpers.push(build_rt_bytes_copy());
        helpers.push(build_rt_bytes_set_u32());
        helpers.push(build_rt_bytes_fill());
    }
    if let (Some(unpack_fn), Some(pack_fn), Some(cmp_mag_fn)) = (
        extra_rt.exact_unpack,
        extra_rt.exact_pack,
        extra_rt.exact_cmp_mag,
    ) {
        helpers.push(build_rt_exact_unpack());
        helpers.push(build_rt_exact_pack(rt.alloc, metering_active));
        helpers.push(build_rt_cmp_mag());
        helpers.push(build_rt_exact_cmp(unpack_fn, cmp_mag_fn));
        helpers.push(build_rt_exact_neg(unpack_fn, pack_fn));
        helpers.push(build_rt_exact_arith(unpack_fn, pack_fn, cmp_mag_fn));
    }

    let total_funcs = helpers.len()
        + program.funcs.len()
        + adapter_funcs.len()
        + bounce_adapter_funcs.len()
        + usize::from(has_entry);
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
        host_import_indices: &host_import_indices,
        opaque_type_ids: &opaque_type_ids,
        default_host_module: &opts.host_import_module,
        rt,
        extra_rt,
        ty_bounce_adapter,
        tail_mode,
        metering_active,
        exc_active_gl,
        exc_val_gl,
        gl_local_sp,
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
            let body = build_wasip1_start(main_zero_arg, exc_active_gl);
            write_u32_leb(&mut sec_code, body.len() as u32);
            sec_code.extend_from_slice(&body);
        }
        WasmFlavor::ComponentCore => {
            let body = build_wasip2_run(main_zero_arg, exc_active_gl);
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

    Ok((out, min_pages))
}

fn small_int_imm_encoding(neg: bool, trimmed_words: &[u64]) -> Option<i64> {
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

fn intern_type(types: &mut Vec<(Vec<u8>, Vec<u8>)>, params: Vec<u8>, results: Vec<u8>) -> u32 {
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

fn write_import_func(out: &mut Vec<u8>, module: &str, name: &str, ty_idx: u32) {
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

fn build_rt_alloc(freelist_base: i32, gl_heap_in_use: Option<u32>) -> Vec<u8> {
    build_rt_alloc_impl(false, freelist_base, gl_heap_in_use)
}

fn build_rt_drop_reuse(
    freelist_base: i32,
    drop_fn_idx: u32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 7);
    b.push(VALTYPE_I32);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);

    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    if mt_meta_base.is_some() {
        // Multi-threaded CAS loop for DropReuse
        b.push(0x03); // loop
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 0);
        b.push(0x22); // local.tee 2 (rc)
        write_u32_leb(&mut b, 2);

        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x46); // rc == 1 -> unique, return src
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        // if rc == i32::MAX || rc <= 0 -> return 0
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, i32::MAX);
        b.push(0x46);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4C); // i32.le_s
        b.push(0x72); // i32.or
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        // CAS(rc -> rc - 1)
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        push_atomic_rmw_cmpxchg_i32(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x47); // prev != rc
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B); // end loop

        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x22);
    write_u32_leb(&mut b, 2);

    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // Do not decrement immortal rc (i32::MAX) or already-nonpositive rc
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, i32::MAX);
    b.push(0x47); // i32.ne
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4E); // i32.gt_s
    b.push(0x71); // i32.and
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x22); // local.tee 2 (rc - 1)
    write_u32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);

    emit_rc_zero_reclaim(
        &mut b,
        None,
        freelist_base,
        drop_fn_idx,
        gl_heap_in_use,
        None,
    );
    b.push(0x0B);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_rc_adjust(
    is_dup: bool,
    heap_init: i32,
    freelist_base: i32,
    _alloc_cookie: bool,
    drop_fn_idx: u32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) -> Vec<u8> {
    // param 0: src (i64) -> ()
    // local 1: ptr (i32), local 2: rc (i32), local 3: bin_tag/slot_addr (i32)
    // drop-only locals: 4: tag (i32), 5: mask/len/state (i32), 6: idx (i32), 7: block_sz (i32),
    // 8: tail_child (i64), 9: cand_child (i64), 10: non_ptr_mask (i32)
    let mut b = Vec::new();
    if is_dup {
        write_u32_leb(&mut b, 1);
        write_u32_leb(&mut b, 3);
        b.push(VALTYPE_I32);
    } else {
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 7);
        b.push(VALTYPE_I32);
        write_u32_leb(&mut b, 2);
        b.push(VALTYPE_I64);
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I32);
        // Outer tail-recursion loop for O(1)-stack drop of deep chains.
        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x21);
        write_u32_leb(&mut b, 8);
    }

    // Reject negative / >32-bit integer or Float64 bitpatterns before wrapping to i32.
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, heap_init + 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71); // i32.and
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    if mt_meta_base.is_some() {
        // Multi-threaded atomic CAS loop for Dup / Drop
        b.push(0x03); // loop
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 0);
        b.push(0x22); // local.tee 2 (rc)
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4C); // i32.le_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, i32::MAX);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(if is_dup { 0x6A } else { 0x6B }); // rc + 1 or rc - 1
        push_atomic_rmw_cmpxchg_i32(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x47); // prev != rc
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B); // end loop

        if !is_dup {
            // Only the unique thread that observed rc == 1 before decrementing reclaims the cell.
            b.push(0x20);
            write_u32_leb(&mut b, 2);
            b.push(0x41);
            write_i32_leb(&mut b, 1);
            b.push(0x46); // prev == 1
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x41);
            write_i32_leb(&mut b, 0);
            b.push(0x21);
            write_u32_leb(&mut b, 2); // local 2 = 0 for emit_rc_zero_reclaim
            emit_rc_zero_reclaim(
                &mut b,
                if is_dup { None } else { Some(heap_init) },
                freelist_base,
                drop_fn_idx,
                gl_heap_in_use,
                mt_meta_base,
            );
            b.push(0x0B);
        }
        if !is_dup {
            b.push(0x20);
            write_u32_leb(&mut b, 8);
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x52); // i64.ne
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(&mut b, 8);
            b.push(0x21);
            write_u32_leb(&mut b, 0);
            b.push(0x0C);
            write_u32_leb(&mut b, 1); // branch to outer tail loop
            b.push(0x0B);
            b.push(0x0B); // end outer tail loop
        }
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4C); // i32.le_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, i32::MAX);
    b.push(0x46); // i32.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    if is_dup {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6A);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 0);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22); // local.tee 2 (rc - 1)
        write_u32_leb(&mut b, 2);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 0);

        // If rc dropped to 0: resolve block_sz, drop traced children, account heap_in_use, and push onto freelist.
        emit_rc_zero_reclaim(
            &mut b,
            Some(heap_init),
            freelist_base,
            drop_fn_idx,
            gl_heap_in_use,
            mt_meta_base,
        );
        b.push(0x20);
        write_u32_leb(&mut b, 8);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x52); // i64.ne
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 8);
        b.push(0x21);
        write_u32_leb(&mut b, 0);
        b.push(0x0C);
        write_u32_leb(&mut b, 1); // branch to outer tail loop
        b.push(0x0B);
        b.push(0x0B); // end outer tail loop
    }
    b.push(0x0B);
    b
}

/// Schedules a candidate child value (top of stack: `i64`) for recursive drop,
/// deferring the last valid heap pointer into `local 8` for tail-loop reclamation.
fn emit_schedule_drop_child(b: &mut Vec<u8>, _heap_init: i32, drop_fn_idx: u32) {
    b.push(0x21); // local.set 9 (cand)
    write_u32_leb(b, 9);
    b.push(0x20);
    write_u32_leb(b, 8);
    b.push(0x42);
    write_i64_leb(b, 0);
    b.push(0x52); // i64.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 8);
    b.push(0x10);
    write_u32_leb(b, drop_fn_idx);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(b, 9);
    b.push(0x21);
    write_u32_leb(b, 8);
}

/// Emits Wasm instructions to reclaim a cell whose `rc` (local 2) just dropped to 0,
/// recursively dropping traced children, updating `gl_heap_in_use`, and pushing onto `freelist_base`.
fn emit_rc_zero_reclaim(
    b: &mut Vec<u8>,
    tail_loop_heap_init: Option<i32>,
    freelist_base: i32,
    drop_fn_idx: u32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) {
    b.push(0x20);
    write_u32_leb(b, 2);
    b.push(0x45); // i32.eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);

    // local 3 = bin_tag = [ptr - 8]
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x6B);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x22);
    write_u32_leb(b, 3);

    // Compute local 7 = block_sz
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    for (idx, &sz) in [16i32, 24, 32, 48, 64, 96, 128].iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, 3);
        b.push(0x41);
        write_i32_leb(b, idx as i32);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x41);
        write_i32_leb(b, sz);
        b.push(0x21);
        write_u32_leb(b, 7);
        b.push(0x0C);
        write_u32_leb(b, 1);
        b.push(0x0B);
    }
    b.push(0x41);
    write_i32_leb(b, 256);
    b.push(0x21);
    write_u32_leb(b, 7);
    b.push(0x0B);
    b.push(0x05);
    if gl_heap_in_use.is_some() {
        b.push(0x20);
        write_u32_leb(b, 3);
        b.push(0x41);
        write_i32_leb(b, -1);
        b.push(0x46);
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x41);
        write_i32_leb(b, 4);
        b.push(0x6B);
        b.push(0x28);
        write_u32_leb(b, 2);
        write_u32_leb(b, 0);
        b.push(0x41);
        write_i32_leb(b, 0x4D49_4D4F_u32 as i32);
        b.push(0x46);
        b.push(0x71);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x41);
        write_i32_leb(b, 16);
        b.push(0x6B);
        b.push(0x28);
        write_u32_leb(b, 2);
        write_u32_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 7);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 7);
        b.push(0x0B);
    } else {
        b.push(0x41);
        write_i32_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 7);
    }
    b.push(0x0B);

    // Recursively drop traced child fields (including TAG_CLOSURE and TAG_TRAMP_MORE captures).
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x22);
    write_u32_leb(b, 4); // tag
    // if tag == TAG_CLOSURE || tag == TAG_TRAMP_MORE || tag == TAG_MUTARRAY
    b.push(0x41);
    write_i32_leb(b, TAG_CLOSURE);
    b.push(0x46);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_TRAMP_MORE as i32);
    b.push(0x46);
    b.push(0x72);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_MUTARRAY);
    b.push(0x46);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // local 10 = non_ptr_mask ([ptr + 12] for TAG_TRAMP_MORE, 0 otherwise)
    if tail_loop_heap_init.is_some() {
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x41);
        write_i32_leb(b, TAG_TRAMP_MORE as i32);
        b.push(0x46);
        b.push(0x04);
        b.push(0x7F); // i32
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x28);
        write_u32_leb(b, 2);
        write_u32_leb(b, 12);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(b, 0);
        b.push(0x0B);
        b.push(0x21);
        write_u32_leb(b, 10);
    }
    // local 4 = elem_base (16 for TAG_MUTARRAY, 24 for TAG_TRAMP_MORE, 32 for TAG_CLOSURE)
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_MUTARRAY);
    b.push(0x46);
    b.push(0x04);
    b.push(0x7F); // i32
    b.push(0x41);
    write_i32_leb(b, 16);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_CLOSURE);
    b.push(0x46);
    b.push(0x04);
    b.push(0x7F); // i32
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x21);
    write_u32_leb(b, 5); // cap_count / len
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6); // idx = 0
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // break if idx >=u count
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // break if block_sz != 0 && ((idx << 3) + elem_base + 8) >u block_sz
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // skip if (non_ptr_mask & 1) != 0, and shift non_ptr_mask >>= 1
    if let Some(heap_init) = tail_loop_heap_init {
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x41);
        write_i32_leb(b, 1);
        b.push(0x71);
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x41);
        write_i32_leb(b, 1);
        b.push(0x76);
        b.push(0x21);
        write_u32_leb(b, 10);
        b.push(0x45); // i32.eqz -> if (bit == 0) drop child
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // rt.drop([ptr + elem_base + (idx << 3)])
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x6A);
        b.push(0x20);
        write_u32_leb(b, 6);
        b.push(0x41);
        write_i32_leb(b, 3);
        b.push(0x74);
        b.push(0x6A);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
        b.push(0x0B);
    } else {
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x6A);
        b.push(0x20);
        write_u32_leb(b, 6);
        b.push(0x41);
        write_i32_leb(b, 3);
        b.push(0x74);
        b.push(0x6A);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x05);
    // else if tag == TAG_THUNK
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_THUNK as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x22);
    write_u32_leb(b, 5); // state
    b.push(0x41);
    write_i32_leb(b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // EVALUATED: drop [ptr + 24] iff (meta & 0x8000_0000) != 0
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x41);
    write_i32_leb(b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x4F);
    b.push(0x72);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 24);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x0B);
    b.push(0x05);
    // UNFORCED: drop cap_count = (meta & 0x7FFF_FFFF) captures starting at offset 24
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // local 5 = cap_count, local 6 = idx = 0
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x41);
    write_i32_leb(b, 0x7FFF_FFFF);
    b.push(0x71);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x4F); // idx >=u cap_count
    b.push(0x0D);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 24);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x05);
    // else: if constructor with arity > 32, scan all fields (ptr_mask for 0..31, uniform boxing for 32..arity)
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x22);
    write_u32_leb(b, 5); // arity
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x4D); // i32.gt_u
    for &non_con_tag in &[
        TAG_BYTEARRAY,
        TAG_STRING,
        TAG_BIGINT as i32,
        TAG_BOXED_I64 as i32,
        TAG_BOXED_F64 as i32,
        TAG_HOST_OPAQUE as i32,
        TAG_TRAMP_DONE as i32,
    ] {
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x41);
        write_i32_leb(b, non_con_tag);
        b.push(0x47); // i32.ne
        b.push(0x71); // i32.and
    }
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // local 4 = arity; local 5 = ptr_mask; local 6 = idx = 0
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x21);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // break if idx >=u arity
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // break if block_sz != 0 && ((idx << 3) + 24) >u block_sz
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // if idx >=u 32 || (mask & 1) != 0 -> rt.drop([ptr + 16 + (idx << 3)])
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x4F);
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x71);
    b.push(0x72); // i32.or
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x0B);
    // mask >>= 1 (unsigned); idx += 1
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x76);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x05);
    // else: scan ptr_mask at [ptr + 12]
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x22);
    write_u32_leb(b, 5); // mask
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6); // idx = 0
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // break if mask == 0
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // break if block_sz != 0 && ((idx << 3) + 24) >u block_sz
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // if (mask & 1) != 0 -> rt.drop([ptr + 16 + (idx << 3)])
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x0B);
    // mask >>= 1 (unsigned); idx += 1
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x76);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);

    if let Some(mt_base) = mt_meta_base {
        if gl_heap_in_use.is_some() {
            b.push(0x20);
            write_u32_leb(b, 7);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x41);
            write_i32_leb(b, mt_base + 12);
            b.push(0x20);
            write_u32_leb(b, 7);
            push_atomic_rmw_sub_i32(b, 0);
            b.push(0x1A);
            b.push(0x0B);
        }
    } else if let Some(g) = gl_heap_in_use {
        b.push(0x20);
        write_u32_leb(b, 7);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x23);
        write_u32_leb(b, g);
        b.push(0x20);
        write_u32_leb(b, 7);
        b.push(0xAD);
        b.push(0x5A); // i64.ge_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x23);
        write_u32_leb(b, g);
        b.push(0x20);
        write_u32_leb(b, 7);
        b.push(0xAD);
        b.push(0x7D); // i64.sub
        b.push(0x24);
        write_u32_leb(b, g);
        b.push(0x05);
        b.push(0x42);
        write_i64_leb(b, 0);
        b.push(0x24);
        write_u32_leb(b, g);
        b.push(0x0B);
        b.push(0x0B);
    }

    // Push ptr onto freelist[bin_tag] if bin_tag <u 8.
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if let Some(mt_base) = mt_meta_base {
        emit_wasm_spin_lock(b, mt_base + 4);
    }
    b.push(0x41);
    write_i32_leb(b, freelist_base);
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x41);
    write_i32_leb(b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A); // slot_addr
    b.push(0x21);
    write_u32_leb(b, 3);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0); // old_head
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8); // [ptr + 8] = old_head
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0); // [slot_addr] = ptr
    if let Some(mt_base) = mt_meta_base {
        emit_wasm_spin_unlock(b, mt_base + 4);
    }
    b.push(0x0B);
    b.push(0x0B);
}

#[allow(clippy::too_many_arguments)]
fn build_rt_force(
    rt: RtFns,
    force_fn_idx: u32,
    ty_thunk: u32,
    has_thunk_table: bool,
    metering_active: bool,
    trap_on_error: bool,
    exc_active_gl: Option<u32>,
    mt_meta_base: Option<i32>,
    gl_tid: Option<u32>,
) -> Vec<u8> {
    // param 0: val (i64) -> i64
    // local 1: ptr (i32), local 2: state (i32, reused as inner ptr2 / cap idx), local 3: meta (i32),
    // local 4: saved_code_idx (i64), local 5: res (i64), local 6: old_res (i64)
    // local 7 (MT only): my_tid (i32)
    let is_mt = mt_meta_base.is_some();
    let mut b = Vec::new();
    write_u32_leb(&mut b, if is_mt { 3 } else { 2 });
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I64);
    if is_mt {
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I32);
    }

    // Reject 64-bit integers outside 32-bit Wasm linear address space.
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // ptr = i32.wrap(val)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);

    // if ptr < DATA_BASE || (ptr & 7) != 0 -> return val
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x49); // i32.lt_u
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71);
    b.push(0x45);
    b.push(0x45); // (ptr & 7) != 0
    b.push(0x72); // i32.or
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // if [ptr + 4] != TAG_THUNK -> return val
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_THUNK as i32);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    if let (Some(mt_base), Some(tid_gl)) = (mt_meta_base, gl_tid) {
        // Initialize per-thread/instance non-zero thread ID in $tid if 0.
        b.push(0x23);
        write_u32_leb(&mut b, tid_gl);
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x45); // i32.eqz
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x41);
        write_i32_leb(&mut b, mt_base + 8);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        push_atomic_rmw_add_i32(&mut b, 0);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6A);
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x24);
        write_u32_leb(&mut b, tid_gl);
        b.push(0x0B);

        // loop $force_loop
        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 8);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
    } else {
        // state = [ptr + 8]
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
    }

    // if state == THUNK_EVALUATED (2)
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x41);
    write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x0F);
    b.push(0x0B);

    // if state == THUNK_STATE_EVALUATING (1)
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATING as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if is_mt {
        // Check if owner_tid == my_tid -> ERR_CYCLIC_THUNK; else wait32 and retry.
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        b.push(0x46); // owner == my_tid
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        if metering_active {
            b.push(0x41);
            write_i32_leb(&mut b, ERR_CYCLIC_THUNK);
            b.push(0x24);
            write_u32_leb(&mut b, GL_ERROR);
        }
        if trap_on_error {
            b.push(0x00); // unreachable
        } else {
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
        }
        b.push(0x0B);
        // memory.atomic.wait32(ptr + 8, EVALUATING, -1)
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATING as i32);
        b.push(0x42);
        write_i64_leb(&mut b, -1);
        push_atomic_wait32(&mut b, 8);
        b.push(0x1A); // drop wait result
        b.push(0x0C);
        write_u32_leb(&mut b, 1); // br $force_loop
        b.push(0x0B);
    } else {
        if metering_active {
            b.push(0x41);
            write_i32_leb(&mut b, ERR_CYCLIC_THUNK);
            b.push(0x24);
            write_u32_leb(&mut b, GL_ERROR);
        }
        if trap_on_error {
            b.push(0x00); // unreachable
        } else {
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
        }
        b.push(0x0B);
    }

    if is_mt {
        // Attempt CAS(UNFORCED -> EVALUATING); if lost, retry $force_loop.
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATING as i32);
        push_atomic_rmw_cmpxchg_i32(&mut b, 8);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x47); // prev != UNFORCED
        b.push(0x0D);
        write_u32_leb(&mut b, 0); // br_if $force_loop
    }

    // state == UNFORCED (0): load saved_code_idx=[ptr+16], saved_meta=[ptr+12]
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // [ptr+8]=EVALUATING (already set by CAS in MT); in MT store owner_tid at [ptr+16]
    if !is_mt {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_BLACKHOLE as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        push_atomic_store_i32(&mut b, 16);
    }

    // res = call_indirect(ty_thunk, i64.extend_i32_u(ptr), i32.wrap(saved_code_idx))
    if has_thunk_table {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0xA7); // i32.wrap_i64
        b.push(0x11); // call_indirect
        write_u32_leb(&mut b, ty_thunk);
        write_u32_leb(&mut b, 0); // table 0
    } else {
        b.push(0x00); // unreachable (no AllocThunk exists in module)
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    if let Some(ea) = exc_active_gl {
        b.push(0x23);
        write_u32_leb(&mut b, ea);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        if is_mt {
            push_atomic_store_i32(&mut b, 8);
        } else {
            b.push(0x36);
            write_u32_leb(&mut b, 2);
            write_u32_leb(&mut b, 8);
        }
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);
    }

    if metering_active && !trap_on_error {
        b.push(0x23);
        write_u32_leb(&mut b, GL_ERROR);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        if is_mt {
            push_atomic_store_i32(&mut b, 8);
        } else {
            b.push(0x36);
            write_u32_leb(&mut b, 2);
            write_u32_leb(&mut b, 8);
        }
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);
    }

    // If evaluation returned another thunk (only possible when result_traced), force it to WHNF before caching.
    {
        let force_fn = force_fn_idx;
        b.push(0x20);
        write_u32_leb(&mut b, 3);
        b.push(0x41);
        write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
        b.push(0x71);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // if res < 0x1_0000_0000
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x42);
        write_i64_leb(&mut b, 0x1_0000_0000);
        b.push(0x53); // i64.lt_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // local 2 (ptr2) = i32.wrap(res)
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        // Check DATA_BASE <= ptr2 && (ptr2 & 7) == 0 && [ptr2+4] == TAG_THUNK
        b.push(0x41);
        write_i32_leb(&mut b, DATA_BASE);
        b.push(0x4F); // i32.ge_u
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71);
        b.push(0x45); // (ptr2 & 7) == 0
        b.push(0x71); // i32.and
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_THUNK as i32);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // old_res (local 6) = res (local 5)
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x21);
        write_u32_leb(&mut b, 6);
        // res = force(old_res)
        b.push(0x20);
        write_u32_leb(&mut b, 6);
        b.push(0x10);
        write_u32_leb(&mut b, force_fn);
        b.push(0x21);
        write_u32_leb(&mut b, 5);
        // drop(old_res)
        b.push(0x20);
        write_u32_leb(&mut b, 6);
        b.push(0x10);
        write_u32_leb(&mut b, rt.drop);
        if let Some(ea) = exc_active_gl {
            b.push(0x23);
            write_u32_leb(&mut b, ea);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x20);
            write_u32_leb(&mut b, 4);
            b.push(0x37);
            write_u32_leb(&mut b, 3);
            write_u32_leb(&mut b, 16);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x41);
            write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
            if is_mt {
                push_atomic_store_i32(&mut b, 8);
            } else {
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 8);
            }
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
            b.push(0x0B);
        }
        if metering_active && !trap_on_error {
            b.push(0x23);
            write_u32_leb(&mut b, GL_ERROR);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x20);
            write_u32_leb(&mut b, 4);
            b.push(0x37);
            write_u32_leb(&mut b, 3);
            write_u32_leb(&mut b, 16);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x41);
            write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
            if is_mt {
                push_atomic_store_i32(&mut b, 8);
            } else {
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 8);
            }
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
            b.push(0x0B);
        }
        b.push(0x0B);
        b.push(0x0B);
        b.push(0x0B);
        b.push(0x0B);
    }

    // Drop captures [ptr + 24 + i*8] for i in 0..(saved_meta & 0x7FFF_FFFF).
    // local 2 = i = 0; cap_count = local 3 & 0x7FFF_FFFF.
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7FFF_FFFF);
    b.push(0x71);
    b.push(0x4F); // i >=u cap_count
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // traced_bit = saved_meta & 0x8000_0000
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // [ptr+24]=res, [ptr+12]=traced_bit (cap_count=0), [ptr+16]=0, [ptr+8]=EVALUATED
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    if is_mt {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
        push_atomic_store_i32(&mut b, 8);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, -1);
        push_atomic_notify(&mut b, 8);
        b.push(0x1A); // drop notify count
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
    }

    // dup res if traced_bit != 0
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    if is_mt {
        b.push(0x0F); // return from inside loop
        b.push(0x0B); // end loop
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x0B);
    b
}

fn build_rt_ref_new(rt: RtFns) -> Vec<u8> {
    // param 0: init(i64) -> i64; local 1: ptr(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_MUTREF);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn build_rt_ref_get(rt: RtFns) -> Vec<u8> {
    // param 0: r(i64) -> i64; local 1: p(i32), local 2: v(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x04);
    b.push(VALTYPE_I64);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x0B);
    b
}

fn build_rt_ref_set(rt: RtFns) -> Vec<u8> {
    // param 0: r(i64), param 1: val(i64) -> i64; local 2: p(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x0B);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_array_new(rt: RtFns) -> Vec<u8> {
    // param 0: len(i64), param 1: init(i64) -> i64
    // local 2: n(i32), 3: ptr(i32), 4: i(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57); // <= 0
    b.push(0x04);
    b.push(VALTYPE_I32);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x0B);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_MUTARRAY);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4A); // i32.gt_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x48); // i32.lt_s
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn build_rt_array_get(rt: RtFns) -> Vec<u8> {
    // param 0: arr(i64), param 1: idx(i64) -> i64
    // local 2: p(i32), local 3: val(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // lt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x5A); // ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x0B);
    b
}

fn build_rt_array_set(rt: RtFns) -> Vec<u8> {
    // param 0: arr(i64), 1: idx(i64), 2: val(i64) -> i64
    // local 3: p(i32), 4: slot(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x5A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_bytes_new(rt: RtFns) -> Vec<u8> {
    // param 0: len(i64) -> i64
    // local 1: n(i32), 2: alloc_sz(i32), 3: ptr(i32), 4: off(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57);
    b.push(0x04);
    b.push(VALTYPE_I32);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x0B);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, !7);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_BYTEARRAY);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);

    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x48);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x48);
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn build_rt_bytes_set() -> Vec<u8> {
    // param 0: b(i64), 1: idx(i64), 2: val(i64) -> i64; local 3: p(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x5A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_bytes_copy() -> Vec<u8> {
    // params: 0: dst(i64), 1: dst_off(i64), 2: src(i64), 3: src_off(i64), 4: len(i64) -> i64
    // locals: 5: dp(i32), 6: sp(i32), 7: dlen(i64), 8: slen(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);

    // dp = i32.wrap(dst); sp = i32.wrap(src)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    b.push(0x45); // dp == 0

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    b.push(0x45); // sp == 0
    b.push(0x72); // i32.or

    // len <= 0 || dst_off < 0 || src_off < 0
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x53); // len < 1 (i.e. len <= 0)
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // dst_off < 0
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // src_off < 0
    b.push(0x72);

    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // dlen = i64.extend_i32_u(i32.load(dp, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 7);

    // dst_off > dlen || len > dlen - dst_off
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x55); // i64.gt_s
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x7D); // i64.sub
    b.push(0x55); // i64.gt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // slen = i64.extend_i32_u(i32.load(sp, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 8);

    // src_off > slen || len > slen - src_off
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x55); // i64.gt_s
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x7D); // i64.sub
    b.push(0x55); // i64.gt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // memory.copy(dp + 16 + i32(dst_off), sp + 16 + i32(src_off), i32(len))
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x6A);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xA7);
    b.push(0x6A);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0xA7);

    b.push(0xFC);
    b.push(0x0A);
    b.push(0x00);
    b.push(0x00);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_bytes_set_u32() -> Vec<u8> {
    // param 0: b(i64), 1: word_idx(i64), 2: val(i64) -> i64; local 3: p(i32), 4: byte_len(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // p = i32.wrap(b); if p == 0 || word_idx < 0 || word_idx >=_u 0x4000_0000 -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0x4000_0000);
    b.push(0x59); // i64.ge_u
    b.push(0x72);

    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // byte_len = i64.extend_i32_u(i32.load(p, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // if (word_idx << 2) + 4 >_u byte_len -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 2);
    b.push(0x86); // i64.shl
    b.push(0x42);
    write_i64_leb(&mut b, 4);
    b.push(0x7C); // i64.add
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x56); // i64.gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // i32.store(align=0, offset=16) at p + (i32(word_idx) << 2)
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A); // i32.add
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7); // i32.wrap_i64
    b.push(0x36); // i32.store
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_bytes_fill() -> Vec<u8> {
    // param 0: dst(i64), 1: off(i64), 2: len(i64), 3: byte_val(i64) -> i64
    // local 4: dp(i32), 5: dlen(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // dp = i32.wrap(dst); if dp == 0 || len <= 0 || off < 0 -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x45);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x53); // len < 1 (len <= 0)
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // off < 0
    b.push(0x72);

    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // dlen = i64.extend_i32_u(i32.load(dp, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    // if off > dlen || len > dlen - off -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x55); // i64.gt_s
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x7D); // i64.sub
    b.push(0x55); // i64.gt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // memory.fill(dp + 16 + i32(off), i32(byte_val), i32(len))
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x6A);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xA7);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);

    b.push(0xFC);
    b.push(0x0B);
    b.push(0x00);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_char_to_str(rt: RtFns) -> Vec<u8> {
    // param 0: cp (i64) -> i64
    // local 1: ptr (i32), local 2: c (i32), local 3: len (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);

    // Replace invalid scalar values (< 0, > 0x10FFFF, or surrogate 0xD800..=0xDFFF) with 0xFFFD
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x10_FFFF);
    b.push(0x56); // i64.gt_u (handles negative as well!)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0xD800);
    b.push(0x5A); // i64.ge_u
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0xDFFF);
    b.push(0x58); // i64.le_u
    b.push(0x71);
    b.push(0x72); // invalid
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0xFFFD);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);

    // alloc 24 bytes: [0: rc=1, 4: TAG_STRING, 8: len, 12: 0, 16: 0i64]
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);

    // Encode UTF-8
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7F);
    b.push(0x4D); // <= 0x7F
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x05);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7FF);
    b.push(0x4D);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 6);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0xC0);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 17);
    b.push(0x05);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0xFFFF);
    b.push(0x4D);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 12);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0xE0);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 6);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 17);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 18);
    b.push(0x05);

    b.push(0x41);
    write_i32_leb(&mut b, 4);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 18);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0xF0);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 12);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 17);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 6);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 18);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 19);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn build_rt_int_to_str(rt: RtFns) -> Vec<u8> {
    // param 0: n (i64) -> i64
    // local 1: ptr (i32), local 2: len (i32), local 3: is_neg (i32), local 4: idx (i32),
    // local 5: u (i64), local 6: tmp (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x7D);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0B);

    // Count decimal digits
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x42);
    write_i64_leb(&mut b, 10);
    b.push(0x80); // i64.div_u
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x52);
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    // alloc 40 bytes (16 header + 24 payload zeroed)
    b.push(0x41);
    write_i32_leb(&mut b, 40);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    for off in [16u32, 24, 32] {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, off);
    }

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 45); // '-'
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x0B);

    // Write digits backwards
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x42);
    write_i64_leb(&mut b, 10);
    b.push(0x82); // rem_u
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 48);
    b.push(0x6A);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x42);
    write_i64_leb(&mut b, 10);
    b.push(0x80);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x4E); // idx >= is_neg
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn build_rt_str_slice(rt: RtFns) -> Vec<u8> {
    // param 0: s (i64), param 1: start (i64), param 2: req_len (i64) -> i64
    // local 3: sp(i32), 4: slen(i32), 5: st(i32), 6: ln(i32), 7: out(i32), 8: i(i32), 9: alloc_sz(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 7);
    b.push(VALTYPE_I32);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x0B);

    // clamp start -> st (local 5)
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57); // start <= 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0xAD);
    b.push(0x59); // start >= slen
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0B);
    b.push(0x0B);

    // clamp len -> ln (local 6) against (slen - st)
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6B);
    b.push(0x21);
    write_u32_leb(&mut b, 6); // max = slen - st
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57); // req_len <= 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x53); // req_len < max
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x0B);
    b.push(0x0B);

    // alloc_sz = 16 + ((ln + 7) & !7)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, !7);
    b.push(0x71);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 9);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 7);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    // zero tail pad word at [out + alloc_sz - 8] if alloc_sz > 16
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x4A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6B);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn build_rt_append(rt: RtFns) -> Vec<u8> {
    // param 0: lhs (i64), param 1: rhs (i64) -> i64
    // local 2: lp (i32), local 3: rp (i32), local 4: len1 (i32), local 5: len2 (i32),
    // local 6: out (i32), local 7: i (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 6);
    b.push(VALTYPE_I32);

    // lp = i32.wrap(lhs), rp = i32.wrap(rhs)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45); // lp == 0 -> return rhs
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // Check tag at lp+4
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x22);
    write_u32_leb(&mut b, 4); // reuse local 4 briefly as tag
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x46); // tag == TAG_STRING
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // String append: len1 = [lp+8], len2 = (rp != 0 ? [rp+8] : 0)
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(0x7F); // returns i32
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    // out = rt_alloc(16 + len1 + len2)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    // header: rc=1, tag=TAG_STRING, len=len1+len2
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);

    // copy len1 bytes from lp+16 to out+16
    emit_byte_copy_loop(&mut b, 2, 6, 4, 16, 7);
    // copy len2 bytes from rp+16 to out+16+len1
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 4); // dst_base = out + len1
    emit_byte_copy_loop(&mut b, 3, 4, 5, 16, 7);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x0F); // return out
    b.push(0x0B); // end if TAG_STRING

    // List append: if tag == 0 (Nil) -> return rhs
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x45); // tag == 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    // Cons(hd, tl): new Cons(hd, rt_append(tl, rhs))
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    // rc = 1, tag = 1, arity = 2
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    // field 0 = [lp+16]
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    // field 1 = rt_append([lp+24], rhs)
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.append);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn emit_byte_copy_loop(
    b: &mut Vec<u8>,
    src_local: u32,
    dst_local: u32,
    len_local: u32,
    offset: u32,
    idx_local: u32,
) {
    // i = 0
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, idx_local);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY); // block $done
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY); // loop $lp
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x20);
    write_u32_leb(b, len_local);
    b.push(0x4F); // i32.ge_u
    b.push(0x0D);
    write_u32_leb(b, 1); // br_if $done
    // dst[offset + i] = src[offset + i]
    b.push(0x20);
    write_u32_leb(b, dst_local);
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, src_local);
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x6A);
    b.push(0x2D); // i32.load8_u
    write_u32_leb(b, 0);
    write_u32_leb(b, offset);
    b.push(0x3A); // i32.store8
    write_u32_leb(b, 0);
    write_u32_leb(b, offset);
    // i += 1
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, idx_local);
    b.push(0x0C);
    write_u32_leb(b, 0); // br $lp
    b.push(0x0B); // end loop
    b.push(0x0B); // end block
}

fn build_rt_str_eq() -> Vec<u8> {
    // param 0: lhs (i64), param 1: rhs (i64) -> i64 (0 or 1)
    // local 2: lp, local 3: rp, local 4: len, local 5: i
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);

    // if lhs == rhs -> return 1
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x51); // i64.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // len = [lp+8]; if [rp+8] != len -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // compare bytes
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x0B);
    b
}

fn build_rt_apply1(has_table: bool, ty_adapter: u32, rt: RtFns, force_fn: Option<u32>) -> Vec<u8> {
    build_rt_apply1_impl(has_table, false, ty_adapter, rt, force_fn, false)
}

fn build_rt_apply1_step(
    has_table: bool,
    has_bounces: bool,
    ty_adapter: u32,
    rt: RtFns,
    force_fn: Option<u32>,
) -> Vec<u8> {
    build_rt_apply1_impl(has_table, has_bounces, ty_adapter, rt, force_fn, true)
}

fn emit_wrap_tramp_done(b: &mut Vec<u8>, rt: RtFns, val_local: u32, ptr_local: u32) {
    // Allocate 24-byte TAG_TRAMP_DONE constructor holding val_local, leave i64 ptr on stack.
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x10);
    write_u32_leb(b, rt.alloc);
    b.push(0x22);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36); // rc = 1
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, TAG_TRAMP_DONE as i32);
    b.push(0x36); // tag = TAG_TRAMP_DONE
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36); // arity = 1
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x36); // ptr_mask = 0
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x20);
    write_u32_leb(b, val_local);
    b.push(0x37); // field 0 = val
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0xAD); // i64.extend_i32_u
}

fn build_rt_apply1_impl(
    has_table: bool,
    has_bounces: bool,
    ty_adapter: u32,
    rt: RtFns,
    force_fn: Option<u32>,
    is_step: bool,
) -> Vec<u8> {
    // param 0: clo (i64), param 1: arg (i64) -> i64
    // closure layout: [0: rc, 4: TAG_CLOSURE, 8: cap_count, 12: total_arity, 16: fn_id(i32), 20: step_fn_id(i32), 24+: caps(i64)]
    // locals: 2(ptr:i32), 3(cap_count:i32), 4(total_arity:i32), 5(new_ptr:i32), 6(i:i32), 7(step_or_done:i32), 8(tmp_val:i64)
    let mut b = Vec::new();
    if is_step {
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 6);
        b.push(VALTYPE_I32);
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I64);
    } else {
        write_u32_leb(&mut b, 1);
        write_u32_leb(&mut b, 5);
        b.push(VALTYPE_I32);
    }

    if !has_table {
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        if is_step {
            b.push(0x21);
            write_u32_leb(&mut b, 8);
            emit_wrap_tramp_done(&mut b, rt, 8, 7);
        }
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    if is_step {
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
    }
    b.push(0x0F);
    b.push(0x0B);

    if let Some(force_idx) = force_fn {
        // If closure pointer points to a TAG_THUNK, force it before reading closure metadata.
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, DATA_BASE);
        b.push(0x4F); // ptr >= DATA_BASE (i32.ge_u)
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71); // ptr & 7
        b.push(0x45); // == 0
        b.push(0x71); // &&
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x3F);
        b.push(0x00); // memory.size
        b.push(0x41);
        write_i32_leb(&mut b, 16);
        b.push(0x74); // << 16
        b.push(0x41);
        write_i32_leb(&mut b, 32);
        b.push(0x6B); // (memory.size << 16) - 32
        b.push(0x4D); // ptr <= mem_bytes - 32 (i32.le_u)
        b.push(0x71);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_THUNK as i32);
        b.push(0x46); // tag == TAG_THUNK
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x10);
        write_u32_leb(&mut b, force_idx);
        b.push(0x22);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x45);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        if is_step {
            b.push(0x21);
            write_u32_leb(&mut b, 8);
            emit_wrap_tramp_done(&mut b, rt, 8, 7);
        }
        b.push(0x0F);
        b.push(0x0B);
        b.push(0x0B);
        b.push(0x0B);
    }

    // cap_count = [ptr+8], total_arity = [ptr+12]
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // if cap_count + 1 >= total_arity -> call_indirect
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x4F); // i32.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if is_step {
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 20); // step_fn_id
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4E); // i32.ge_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        let _ = has_bounces;
        b.push(0x41);
        write_i32_leb(&mut b, 0x3FFF_FFFF);
        b.push(0x71); // i32.and
        b.push(0x11);
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 16); // fn_id
        b.push(0x11);
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0);
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
        b.push(0x0F);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 16); // fn_id
        b.push(0x11); // call_indirect
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0); // table 0
        b.push(0x0F);
    }
    b.push(0x0B);

    // Partial application: allocate new closure with 32 + (cap_count + 1) * 8 bytes
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    // rc = 1, tag = TAG_CLOSURE, cap_count + 1, total_arity, fn_id, step_fn_id
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_CLOSURE);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 16);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 16);
    // copy step_fn_id at offset 20
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 20);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 20);

    // copy cap_count i64 fields from ptr+32 to new_ptr+32
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    // dup copied capture: rt.dup([new_ptr + 32 + i*8])
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // new_ptr[32 + cap_count*8] = arg
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xAD);
    if is_step {
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
    }
    b.push(0x0B);
    b
}

fn build_closure_adapter(target_fn_idx: u32, arity: usize) -> Vec<u8> {
    // param 0: clo_ptr (i32), param 1: last_arg (i64) -> i64
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0); // 0 extra locals
    for i in 0..arity.saturating_sub(1) {
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x29); // i64.load
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, (32 + i * 8) as u32);
    }
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, target_fn_idx);
    b.push(0x0B);
    b
}

fn build_bounce_adapter(target_fn_idx: u32, arity: usize) -> Vec<u8> {
    // param 0: bounce_ptr (i32) -> i64
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0); // 0 extra locals
    for i in 0..arity {
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x29); // i64.load
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, (24 + i * 8) as u32);
    }
    b.push(0x10);
    write_u32_leb(&mut b, target_fn_idx);
    b.push(0x0B);
    b
}

fn build_rt_list_length() -> Vec<u8> {
    // param 0: xs (i64) -> i64
    // local 1: ptr (i32), local 2: count (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if ptr == 0 || tag == 0 -> break
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    // count += 1; ptr = i32.wrap([ptr+24])
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x7C);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b
}

fn build_rt_list_reverse(rt: RtFns) -> Vec<u8> {
    // param 0: xs (i64) -> i64
    // local 1: ptr (i32), local 2: node (i32), local 3: acc (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // acc = Nil (alloc tag 0, arity 0)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // node = rt_alloc(32), rc=1, tag=1, arity=2, f0=[ptr+16], f1=acc
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x0B);
    b
}

fn build_rt_list_range(rt: RtFns) -> Vec<u8> {
    // param 0: a (i64), param 1: b (i64) -> i64
    // local 2: node (i32), local 3: cur (i64), local 4: acc (i64), local 5: box_ptr (i32), local 6: boxed_val (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 4);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // acc = Nil
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // cur = b
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if cur < a -> break
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // boxed_val = ((cur << 1) >> 1 == cur) ? ((cur << 1) | 1) : alloc_boxed_i64(cur)
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x86); // i64.shl
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x87); // i64.shr_s
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x51); // i64.eq
    b.push(0x04);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x86); // i64.shl
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x84); // i64.or
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_BOXED_I64 as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(&mut b, 6);

    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // cur -= 1
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x7D);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x0B);
    b
}

#[derive(Clone, Copy)]
struct WasmFuncMeta {
    wasm_idx: u32,
    arity: usize,
    adapter_idx: Option<u32>,
    bounce_adapter_idx: Option<u32>,
    thunk_table_idx: Option<u32>,
    step_id: i32,
}

struct WasmFuncLookup<'a> {
    syms: RefSymTable<'a>,
    meta: Vec<WasmFuncMeta>,
}

impl<'a> WasmFuncLookup<'a> {
    #[inline]
    fn get(&self, name: &str) -> Option<WasmFuncMeta> {
        self.syms.get(name).map(|id| self.meta[id.as_usize()])
    }
}

struct WasmEmitEnv<'a> {
    direct_control_flow: bool,
    is_mt: bool,
    fn_lookup: &'a WasmFuncLookup<'a>,
    string_addrs: &'a SymMap<i32>,
    bigint_addrs: &'a BTreeMap<(bool, Vec<u64>), i32>,
    closure_addrs: &'a SymMap<i32>,
    host_import_indices: &'a BTreeMap<(String, String), u32>,
    opaque_type_ids: &'a BTreeMap<String, u32>,
    default_host_module: &'a str,
    rt: RtFns,
    extra_rt: ExtraRtFns,
    ty_bounce_adapter: u32,
    tail_mode: TailCallMode,
    metering_active: bool,
    exc_active_gl: Option<u32>,
    exc_val_gl: Option<u32>,
    gl_local_sp: Option<u32>,
    heap_init: i32,
}

struct EmitCtx<'a> {
    is_mt: bool,
    fn_lookup: &'a WasmFuncLookup<'a>,
    string_addrs: &'a SymMap<i32>,
    bigint_addrs: &'a BTreeMap<(bool, Vec<u64>), i32>,
    closure_addrs: &'a SymMap<i32>,
    host_import_indices: &'a BTreeMap<(String, String), u32>,
    opaque_type_ids: &'a BTreeMap<String, u32>,
    default_host_module: &'a str,
    rt: RtFns,
    extra_rt: ExtraRtFns,
    ty_bounce_adapter: u32,
    tail_mode: TailCallMode,
    metering_active: bool,
    exc_active_gl: Option<u32>,
    exc_val_gl: Option<u32>,
    gl_local_sp: Option<u32>,
    local_sp_save: Option<u32>,
    local_base: Option<u32>,
    local_alloc_offsets: BTreeMap<VReg, i32>,
    vreg_types: &'a [ValType],
    vreg_to_local: Vec<u32>,
    pc_local: u32,
    tmp_i32_local: u32,
    tmp_i64_base: u32,
    tmp_v128_base: u32,
    heap_init: i32,
}

impl<'a> EmitCtx<'a> {
    #[inline]
    fn local_of(&self, v: VReg) -> u32 {
        self.vreg_to_local[v]
    }
}

fn build_ssa_func_body(func: &SsaFunc, env: &WasmEmitEnv<'_>) -> Result<Vec<u8>, LowerError> {
    let mut vreg_to_local = vec![u32::MAX; func.num_vregs];
    let mut next_local = 0u32;
    for &p in &func.params {
        if p >= vreg_to_local.len() {
            vreg_to_local.resize(p + 1, u32::MAX);
        }
        vreg_to_local[p] = next_local;
        next_local += 1;
    }
    let non_param_start = next_local;
    let mut simd_vregs = Vec::new();
    for (v, slot) in vreg_to_local.iter_mut().enumerate().take(func.num_vregs) {
        if *slot == u32::MAX {
            let is_simd = matches!(
                func.vreg_types.get(v),
                Some(ValType::Simd128 | ValType::Simd256)
            );
            if is_simd {
                simd_vregs.push(v);
            } else {
                *slot = next_local;
                next_local += 1;
            }
        }
    }
    let extra_i64_temps = max_block_arg_count(func).max(2) as u32;
    let tmp_i64_base = next_local;
    next_local += extra_i64_temps;
    let i64_locals_count = next_local - non_param_start;

    let pc_local = next_local;
    let tmp_i32_local = next_local + 1;

    let mut local_alloc_offsets = BTreeMap::new();
    let mut total_local_bytes: i32 = 0;
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::AllocCon {
                dst,
                fields,
                is_local: true,
                ..
            } = inst
            {
                let sz = 16 + (fields.len() as i32) * 8;
                local_alloc_offsets.insert(*dst, total_local_bytes);
                total_local_bytes += sz;
            }
        }
    }
    let has_locals = !local_alloc_offsets.is_empty() && env.gl_local_sp.is_some();
    let (local_sp_save, local_base, i32_locals_count) = if has_locals {
        (Some(next_local + 2), Some(next_local + 3), 4u32)
    } else {
        (None, None, 2u32)
    };
    let v128_start = next_local + i32_locals_count;
    for (idx, v) in simd_vregs.iter().enumerate() {
        vreg_to_local[*v] = v128_start + idx as u32;
    }
    let extra_v128_temps = if simd_vregs.is_empty() {
        0
    } else {
        max_block_arg_count(func).max(1) as u32
    };
    let tmp_v128_base = v128_start + simd_vregs.len() as u32;
    let v128_locals_count = simd_vregs.len() as u32 + extra_v128_temps;

    let ctx = EmitCtx {
        is_mt: env.is_mt,
        fn_lookup: env.fn_lookup,
        string_addrs: env.string_addrs,
        bigint_addrs: env.bigint_addrs,
        closure_addrs: env.closure_addrs,
        host_import_indices: env.host_import_indices,
        opaque_type_ids: env.opaque_type_ids,
        default_host_module: env.default_host_module,
        rt: env.rt,
        extra_rt: env.extra_rt,
        ty_bounce_adapter: env.ty_bounce_adapter,
        tail_mode: env.tail_mode,
        metering_active: env.metering_active,
        exc_active_gl: env.exc_active_gl,
        exc_val_gl: env.exc_val_gl,
        gl_local_sp: env.gl_local_sp,
        local_sp_save,
        local_base,
        local_alloc_offsets,
        vreg_types: &func.vreg_types,
        vreg_to_local,
        pc_local,
        tmp_i32_local,
        tmp_i64_base,
        tmp_v128_base,
        heap_init: env.heap_init,
    };

    let mut b = Vec::new();
    write_u32_leb(&mut b, if v128_locals_count > 0 { 3 } else { 2 });
    write_u32_leb(&mut b, i64_locals_count);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, i32_locals_count);
    b.push(VALTYPE_I32);
    if v128_locals_count > 0 {
        write_u32_leb(&mut b, v128_locals_count);
        b.push(VALTYPE_V128);
    }

    if let (Some(gl_sp), Some(sp_save), Some(lbase)) = (env.gl_local_sp, local_sp_save, local_base)
    {
        // sp_save = global.get $local_sp
        b.push(0x23);
        write_u32_leb(&mut b, gl_sp);
        b.push(0x22);
        write_u32_leb(&mut b, sp_save);
        b.push(0x41);
        write_i32_leb(&mut b, total_local_bytes);
        b.push(0x6A); // i32.add
        b.push(0x41);
        write_i32_leb(&mut b, DATA_BASE);
        b.push(0x4D); // i32.le_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, sp_save);
        b.push(0x22);
        write_u32_leb(&mut b, lbase);
        b.push(0x41);
        write_i32_leb(&mut b, total_local_bytes);
        b.push(0x6A);
        b.push(0x24);
        write_u32_leb(&mut b, gl_sp);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, total_local_bytes);
        b.push(0x10);
        write_u32_leb(&mut b, env.rt.alloc);
        b.push(0x21);
        write_u32_leb(&mut b, lbase);
        b.push(0x0B);
    }

    if let Some(consume_fn) = env.extra_rt.consume_fuel {
        b.push(0x42);
        write_i64_leb(&mut b, 1);
        b.push(0x10);
        write_u32_leb(&mut b, consume_fn);
    }

    if func.blocks.len() == 1
        && !matches!(
            func.blocks[0].term,
            SsaTerm::Br { .. } | SsaTerm::CondBr { .. }
        )
    {
        for inst in &func.blocks[0].insts {
            emit_inst(&ctx, &mut b, inst)?;
        }
        emit_term(&ctx, &mut b, func, 0, &func.blocks[0].term, None)?;
        b.push(0x0B);
        return Ok(b);
    }

    if env.direct_control_flow && emit_structured_control_flow(&ctx, &mut b, func)? {
        b.push(0x0B);
        return Ok(b);
    }

    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, ctx.pc_local);

    let n = func.blocks.len();
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    for _ in 0..n {
        b.push(0x02);
        b.push(BLOCKTYPE_EMPTY);
    }
    b.push(0x20);
    write_u32_leb(&mut b, ctx.pc_local);
    b.push(0x0E);
    write_u32_leb(&mut b, n as u32);
    for idx in 0..n {
        write_u32_leb(&mut b, idx as u32);
    }
    write_u32_leb(&mut b, 0);

    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        b.push(0x0B);
        for inst in &bb.insts {
            emit_inst(&ctx, &mut b, inst)?;
        }
        let loop_depth = (n - 1 - bb_idx) as u32;
        emit_term(&ctx, &mut b, func, bb_idx, &bb.term, Some(loop_depth))?;
    }
    b.push(0x0B);
    b.push(0x00);
    b.push(0x0B);
    Ok(b)
}

/// Direct emission for shapes whose complete CFG is recognized up front.
fn emit_structured_control_flow(
    ctx: &EmitCtx<'_>,
    bytes: &mut Vec<u8>,
    func: &SsaFunc,
) -> Result<bool, LowerError> {
    let blocks = &func.blocks;
    let terminal =
        |id: BlockId| !matches!(blocks[id].term, SsaTerm::Br { .. } | SsaTerm::CondBr { .. });
    let emit_block = |out: &mut Vec<u8>, id: BlockId| -> Result<(), LowerError> {
        for inst in &blocks[id].insts {
            emit_inst(ctx, out, inst)?;
        }
        Ok(())
    };
    let emit_terminal =
        |out: &mut Vec<u8>, id: BlockId| emit_term(ctx, out, func, id, &blocks[id].term, None);
    let test = |out: &mut Vec<u8>, cond: VReg, invert: bool| {
        out.push(0x20); // local.get
        write_u32_leb(out, ctx.local_of(cond));
        out.push(0x50); // i64.eqz
        if !invert {
            out.push(0x45); // i32.eqz
        }
    };
    if let SsaTerm::CondBr {
        cond,
        then_target,
        then_args,
        else_target,
        else_args,
    } = &blocks[0].term
        && *then_target != 0
        && *else_target != 0
        && then_target != else_target
    {
        let left = *then_target;
        let right = *else_target;
        let join = match (&blocks[left].term, &blocks[right].term) {
            (SsaTerm::Br { target: a, .. }, SsaTerm::Br { target: b, .. })
                if blocks.len() == 4 && a == b && ![0, left, right].contains(a) && terminal(*a) =>
            {
                Some(*a)
            }
            _ if blocks.len() == 3 && terminal(left) && terminal(right) => None,
            _ => return Ok(false),
        };
        emit_block(bytes, 0)?;
        test(bytes, *cond, false);
        bytes.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
        for (arm_index, (id, args)) in [(left, then_args), (right, else_args)]
            .into_iter()
            .enumerate()
        {
            if arm_index == 1 {
                bytes.push(0x05); // else
            }
            emit_edge_args(ctx, bytes, func, id, args);
            emit_block(bytes, id)?;
            if let SsaTerm::Br { target, args } = &blocks[id].term {
                emit_edge_args(ctx, bytes, func, *target, args);
            } else {
                emit_terminal(bytes, id)?;
            }
        }
        bytes.push(0x0B);
        if let Some(join) = join {
            emit_block(bytes, join)?;
            emit_terminal(bytes, join)?;
        } else {
            bytes.push(0x00); // both arms terminate
        }
        return Ok(true);
    }
    if blocks.len() == 4
        && let SsaTerm::Br {
            target: header,
            args: enter_args,
        } = &blocks[0].term
        && *header != 0
        && let SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } = &blocks[*header].term
        && ![0, *header].contains(then_target)
        && ![0, *header].contains(else_target)
        && then_target != else_target
    {
        let side_is_backedge = |id: BlockId| matches!(&blocks[id].term, SsaTerm::Br { target, .. } if target == header);
        let (body, body_args, exit, exit_args, exit_on_false) =
            if side_is_backedge(*then_target) && terminal(*else_target) {
                (*then_target, then_args, *else_target, else_args, true)
            } else if side_is_backedge(*else_target) && terminal(*then_target) {
                (*else_target, else_args, *then_target, then_args, false)
            } else {
                return Ok(false);
            };
        emit_block(bytes, 0)?;
        emit_edge_args(ctx, bytes, func, *header, enter_args);
        bytes.extend_from_slice(&[0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]); // block; loop
        emit_block(bytes, *header)?;
        test(bytes, *cond, exit_on_false);
        bytes.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
        emit_edge_args(ctx, bytes, func, exit, exit_args);
        bytes.extend_from_slice(&[0x0C, 0x02, 0x0B]); // br outer block; end if
        emit_edge_args(ctx, bytes, func, body, body_args);
        emit_block(bytes, body)?;
        let SsaTerm::Br { args, .. } = &blocks[body].term else {
            unreachable!()
        };
        emit_edge_args(ctx, bytes, func, *header, args);
        bytes.extend_from_slice(&[0x0C, 0x00, 0x0B, 0x0B]); // br loop; end loop; end block
        emit_block(bytes, exit)?;
        emit_terminal(bytes, exit)?;
        return Ok(true);
    }
    Ok(false)
}

fn max_block_arg_count(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .map(|b| b.params.len())
        .max()
        .unwrap_or(0)
}

fn emit_apply_closure_seq(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    last_is_step: bool,
) {
    if args.is_empty() {
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(closure));
        b.push(0x21);
        write_u32_leb(b, ctx.local_of(dst));
        return;
    }
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(closure));
    let last = args.len() - 1;
    for (idx, a) in args.iter().enumerate() {
        if idx > 0 {
            b.push(0x22); // local.tee dst (save prev closure)
            write_u32_leb(b, ctx.local_of(dst));
        }
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*a));
        b.push(0x10);
        write_u32_leb(
            b,
            if last_is_step && idx == last {
                ctx.rt.apply1_step
            } else {
                ctx.rt.apply1
            },
        );
        if idx > 0 {
            b.push(0x20); // local.get dst (prev closure)
            write_u32_leb(b, ctx.local_of(dst));
            b.push(0x10);
            write_u32_leb(b, ctx.rt.drop);
        }
    }
    b.push(0x21);
    write_u32_leb(b, ctx.local_of(dst));
}

fn emit_inst(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, inst: &SsaInst) -> Result<(), LowerError> {
    match inst {
        SsaInst::ConstInt { dst, val } => {
            b.push(0x42);
            write_i64_leb(b, *val);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstBool { dst, val } => {
            b.push(0x42);
            write_i64_leb(b, i64::from(*val));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstStr { dst, text } => {
            let addr = *ctx.string_addrs.get(text).expect("string literal address");
            b.push(0x42);
            write_i64_leb(b, addr as i64);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::HostOpaqueLit {
            dst,
            type_tag,
            handle,
        } => {
            let box_fn = ctx
                .extra_rt
                .box_opaque
                .ok_or_else(|| LowerError::new("missing box_opaque helper"))?;
            let tid = *ctx.opaque_type_ids.get(type_tag).unwrap_or(&0) as i32;
            b.push(0x41);
            write_i32_leb(b, tid);
            b.push(0x42);
            write_i64_leb(b, *handle as i64);
            b.push(0x10);
            write_u32_leb(b, box_fn);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BigIntLit { dst, neg, words } => {
            let mut trimmed = words.clone();
            while let Some(&0) = trimmed.last() {
                trimmed.pop();
            }
            let val = if let Some(imm) = small_int_imm_encoding(*neg, &trimmed) {
                imm
            } else {
                let key = (*neg, trimmed);
                ctx.bigint_addrs[&key] as i64
            };
            b.push(0x42);
            write_i64_leb(b, val);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstFloat { dst, bits } => {
            b.push(0x42);
            write_i64_leb(b, *bits as i64);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnOp { dst, op, arg } => {
            match op {
                PrimOp::Neg => {
                    if ctx.vreg_types.get(*arg).copied() == Some(ValType::SmallInt)
                        || ctx.vreg_types.get(*dst).copied() == Some(ValType::SmallInt)
                    {
                        let neg_fn = ctx
                            .extra_rt
                            .exact_neg
                            .ok_or_else(|| LowerError::new("missing exact_neg helper"))?;
                        b.push(0x20);
                        write_u32_leb(b, ctx.local_of(*arg));
                        b.push(0x10);
                        write_u32_leb(b, neg_fn);
                    } else {
                        b.push(0x42);
                        write_i64_leb(b, 0);
                        b.push(0x20);
                        write_u32_leb(b, ctx.local_of(*arg));
                        b.push(0x7D);
                    }
                }
                PrimOp::BitNot => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, -1);
                    b.push(0x85); // i64.xor
                }
                PrimOp::FNeg | PrimOp::FSqrt | PrimOp::FAbs | PrimOp::FRound32 => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xBF); // f64.reinterpret_i64
                    match op {
                        PrimOp::FNeg => b.push(0x9A),
                        PrimOp::FAbs => b.push(0x99),
                        PrimOp::FSqrt => b.push(0x9F),
                        PrimOp::FRound32 => {
                            b.push(0xB6); // f32.demote_f64
                            b.push(0xBB); // f64.promote_f32
                        }
                        _ => unreachable!(),
                    }
                    b.push(0xBD); // i64.reinterpret_f64
                }
                PrimOp::IntToFloat => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xB9); // f64.convert_i64_s
                    b.push(0xBD); // i64.reinterpret_f64
                }
                PrimOp::FloatToInt => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xBF); // f64.reinterpret_i64
                    b.push(0xB0); // i64.trunc_f64_s
                }
                PrimOp::StrLen | PrimOp::ArrayLen | PrimOp::BytesLen => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0x22);
                    write_u32_leb(b, ctx.tmp_i32_local);
                    b.push(0x45); // == 0
                    b.push(0x04);
                    b.push(VALTYPE_I64);
                    b.push(0x42);
                    write_i64_leb(b, 0);
                    b.push(0x05);
                    b.push(0x20);
                    write_u32_leb(b, ctx.tmp_i32_local);
                    b.push(0x28); // i32.load
                    write_u32_leb(b, 2);
                    write_u32_leb(b, 8);
                    b.push(0xAD); // i64.extend_i32_u
                    b.push(0x0B);
                }
                PrimOp::RefNew => {
                    let f = ctx
                        .extra_rt
                        .ref_new
                        .ok_or_else(|| LowerError::new("missing ref_new helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::RefGet => {
                    let f = ctx
                        .extra_rt
                        .ref_get
                        .ok_or_else(|| LowerError::new("missing ref_get helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::BytesNew => {
                    let f = ctx
                        .extra_rt
                        .bytes_new
                        .ok_or_else(|| LowerError::new("missing bytes_new helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::CharToStr => {
                    let f = ctx
                        .extra_rt
                        .char_to_str
                        .ok_or_else(|| LowerError::new("missing char_to_str helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::IntToStr => {
                    let f = ctx
                        .extra_rt
                        .int_to_str
                        .ok_or_else(|| LowerError::new("missing int_to_str helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::ExactIsSmall => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x83); // i64.and
                }
                PrimOp::ExactSmallVal => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x87); // i64.shr_s
                }
                PrimOp::ExactFromSmall => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x86); // i64.shl
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x84); // i64.or
                }
                _ => return Err(LowerError::new("unsupported unary op")),
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::TriOp {
            dst,
            op,
            arg0,
            arg1,
            arg2,
        } => match op {
            PrimOp::StrSlice | PrimOp::ArraySet | PrimOp::BytesSet | PrimOp::BytesSetU32 => {
                let f = match op {
                    PrimOp::StrSlice => ctx
                        .extra_rt
                        .str_slice
                        .ok_or_else(|| LowerError::new("missing str_slice helper"))?,
                    PrimOp::ArraySet => ctx
                        .extra_rt
                        .array_set
                        .ok_or_else(|| LowerError::new("missing array_set helper"))?,
                    PrimOp::BytesSet => ctx
                        .extra_rt
                        .bytes_set
                        .ok_or_else(|| LowerError::new("missing bytes_set helper"))?,
                    PrimOp::BytesSetU32 => ctx
                        .extra_rt
                        .bytes_set_u32
                        .ok_or_else(|| LowerError::new("missing bytes_set_u32 helper"))?,
                    _ => unreachable!(),
                };
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg0));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg1));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg2));
                b.push(0x10);
                write_u32_leb(b, f);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            _ => return Err(LowerError::new("unsupported ternary op")),
        },
        SsaInst::BytesCopy {
            dst,
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
        } => {
            let f = ctx
                .extra_rt
                .bytes_copy
                .ok_or_else(|| LowerError::new("missing bytes_copy helper"))?;
            for r in [*dst_bytes, *dst_off, *src_bytes, *src_off, *len] {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(r));
            }
            b.push(0x10);
            write_u32_leb(b, f);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BytesFill {
            dst,
            dst_bytes,
            off,
            len,
            byte_val,
        } => {
            let f = ctx
                .extra_rt
                .bytes_fill
                .ok_or_else(|| LowerError::new("missing bytes_fill helper"))?;
            for r in [*dst_bytes, *off, *len, *byte_val] {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(r));
            }
            b.push(0x10);
            write_u32_leb(b, f);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            if matches!(op, PrimOp::UDiv | PrimOp::UMod) {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x51); // i64.eq
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(if *op == PrimOp::UDiv { 0x80 } else { 0x82 });
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if *op == PrimOp::BytesGetU32 {
                // If ba==0 || idx < 0 || idx >=_u 0x4000_0000 || (idx << 2) + 4 >_u [ba+8] -> 0 else u32[ba+16+idx*4]
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0xA7);
                b.push(0x22);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x45);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x53); // idx < 0
                b.push(0x72);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0x4000_0000);
                b.push(0x59); // idx >=_u 0x4000_0000
                b.push(0x72);
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 2);
                b.push(0x86); // i64.shl
                b.push(0x42);
                write_i64_leb(b, 4);
                b.push(0x7C); // i64.add
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x56); // (idx*4)+4 >_u len
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0xA7);
                b.push(0x41);
                write_i32_leb(b, 2);
                b.push(0x74); // i32.shl
                b.push(0x6A); // i32.add
                b.push(0x28); // i32.load
                write_u32_leb(b, 0);
                write_u32_leb(b, 16);
                b.push(0xAD); // i64.extend_i32_u
                b.push(0x0B);
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if matches!(op, PrimOp::StrByteAt | PrimOp::BytesGet) {
                // If s==0 || idx < 0 || idx >= [s+8] -> -1 else byte[s+16+idx]
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0xA7);
                b.push(0x22);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x45);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x53); // idx < 0
                b.push(0x72);
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, -1);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x5A); // idx >= len
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, -1);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0xA7);
                b.push(0x6A);
                b.push(0x2D); // i32.load8_u
                write_u32_leb(b, 0);
                write_u32_leb(b, 16);
                b.push(0xAD);
                b.push(0x0B);
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if matches!(op, PrimOp::RefSet | PrimOp::ArrayNew | PrimOp::ArrayGet) {
                let f = match op {
                    PrimOp::RefSet => ctx
                        .extra_rt
                        .ref_set
                        .ok_or_else(|| LowerError::new("missing ref_set helper"))?,
                    PrimOp::ArrayNew => ctx
                        .extra_rt
                        .array_new
                        .ok_or_else(|| LowerError::new("missing array_new helper"))?,
                    PrimOp::ArrayGet => ctx
                        .extra_rt
                        .array_get
                        .ok_or_else(|| LowerError::new("missing array_get helper"))?,
                    _ => unreachable!(),
                };
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x10);
                write_u32_leb(b, f);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            let is_exact = (ctx.vreg_types.get(*lhs).copied() == Some(ValType::SmallInt)
                || ctx.vreg_types.get(*rhs).copied() == Some(ValType::SmallInt)
                || ctx.vreg_types.get(*dst).copied() == Some(ValType::SmallInt))
                && matches!(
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
                );
            if is_exact {
                let arith_fn = ctx
                    .extra_rt
                    .exact_arith
                    .ok_or_else(|| LowerError::new("missing exact_arith helper"))?;
                let cmp_fn = ctx
                    .extra_rt
                    .exact_cmp
                    .ok_or_else(|| LowerError::new("missing exact_cmp helper"))?;
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                match op {
                    PrimOp::Add => {
                        b.push(0x41);
                        write_i32_leb(b, 0);
                        b.push(0x10);
                        write_u32_leb(b, arith_fn);
                    }
                    PrimOp::Sub => {
                        b.push(0x41);
                        write_i32_leb(b, 1);
                        b.push(0x10);
                        write_u32_leb(b, arith_fn);
                    }
                    PrimOp::Mul => {
                        b.push(0x41);
                        write_i32_leb(b, 2);
                        b.push(0x10);
                        write_u32_leb(b, arith_fn);
                    }
                    PrimOp::Eq | PrimOp::Ne | PrimOp::Lt | PrimOp::Gt | PrimOp::Le | PrimOp::Ge => {
                        b.push(0x10);
                        write_u32_leb(b, cmp_fn);
                        b.push(0x42);
                        write_i64_leb(b, 0);
                        b.push(match op {
                            PrimOp::Eq => 0x51,
                            PrimOp::Ne => 0x52,
                            PrimOp::Lt => 0x53,
                            PrimOp::Gt => 0x55,
                            PrimOp::Le => 0x57,
                            PrimOp::Ge => 0x59,
                            _ => unreachable!(),
                        });
                        b.push(0xAC); // i64.extend_i32_s
                    }
                    _ => unreachable!(),
                }
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*lhs));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*rhs));
            match op {
                PrimOp::Add => b.push(0x7C),
                PrimOp::Sub => b.push(0x7D),
                PrimOp::Mul => b.push(0x7E),
                PrimOp::Div => b.push(0x7F),
                PrimOp::Mod => b.push(0x81),
                PrimOp::Eq => {
                    b.push(0x51);
                    b.push(0xAC);
                }
                PrimOp::Ne => {
                    b.push(0x52);
                    b.push(0xAC);
                }
                PrimOp::Lt => {
                    b.push(0x53);
                    b.push(0xAC);
                }
                PrimOp::Gt => {
                    b.push(0x55);
                    b.push(0xAC);
                }
                PrimOp::Le => {
                    b.push(0x57);
                    b.push(0xAC);
                }
                PrimOp::Ge => {
                    b.push(0x59);
                    b.push(0xAC);
                }
                PrimOp::Append => {
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.append);
                }
                PrimOp::StrEq => {
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.str_eq);
                }
                PrimOp::BitAnd => b.push(0x83),
                PrimOp::BitOr => b.push(0x84),
                PrimOp::BitXor => b.push(0x85),
                PrimOp::Shl => b.push(0x86),
                PrimOp::AShr => b.push(0x87),
                PrimOp::LShr => b.push(0x88),
                PrimOp::ULt => {
                    b.push(0x54);
                    b.push(0xAC);
                }
                PrimOp::ULe => {
                    b.push(0x58);
                    b.push(0xAC);
                }
                PrimOp::UGt => {
                    b.push(0x56);
                    b.push(0xAC);
                }
                PrimOp::UGe => {
                    b.push(0x5A);
                    b.push(0xAC);
                }
                PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv => {
                    // Convert both i64 bit operands on stack to f64 via drop+repush or scratch:
                    // Pop rhs/lhs? Wait: rhs is on top of stack; simplest is emit clean local reloads!
                    b.push(0x1A); // drop rhs
                    b.push(0x1A); // drop lhs
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*lhs));
                    b.push(0xBF);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*rhs));
                    b.push(0xBF);
                    b.push(match op {
                        PrimOp::FAdd => 0xA0,
                        PrimOp::FSub => 0xA1,
                        PrimOp::FMul => 0xA2,
                        PrimOp::FDiv => 0xA3,
                        _ => unreachable!(),
                    });
                    b.push(0xBD);
                }
                PrimOp::FEq
                | PrimOp::FNe
                | PrimOp::FLt
                | PrimOp::FLe
                | PrimOp::FGt
                | PrimOp::FGe => {
                    b.push(0x1A);
                    b.push(0x1A);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*lhs));
                    b.push(0xBF);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*rhs));
                    b.push(0xBF);
                    b.push(match op {
                        PrimOp::FEq => 0x61,
                        PrimOp::FNe => 0x62,
                        PrimOp::FLt => 0x63,
                        PrimOp::FGt => 0x64,
                        PrimOp::FLe => 0x65,
                        PrimOp::FGe => 0x66,
                        _ => unreachable!(),
                    });
                    b.push(0xAC);
                }
                _ => return Err(LowerError::new("unsupported binary op")),
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*then_val));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*else_val));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*cond));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x1B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::AllocCon {
            dst,
            tag,
            fields,
            is_local,
        } => {
            if *is_local
                && let (Some(lbase), Some(&off)) =
                    (ctx.local_base, ctx.local_alloc_offsets.get(dst))
            {
                b.push(0x20);
                write_u32_leb(b, lbase);
                if off != 0 {
                    b.push(0x41);
                    write_i32_leb(b, off);
                    b.push(0x6A);
                }
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
            } else {
                let byte_size = 16 + (fields.len() as i32) * 8;
                b.push(0x41);
                write_i32_leb(b, byte_size);
                b.push(0x10);
                write_u32_leb(b, ctx.rt.alloc);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
            }
            emit_init_con_fields(ctx, b, *tag, fields);
            if *is_local && ctx.local_base.is_some() && ctx.local_alloc_offsets.contains_key(dst) {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x41);
                write_i32_leb(b, i32::MAX);
                b.push(0x36);
                write_u32_leb(b, 2);
                write_u32_leb(b, 0);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            if ctx.is_mt {
                push_atomic_load_i32(b, 0);
            } else {
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 0);
            }
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x46);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x10);
            write_u32_leb(b, ctx.rt.drop_reuse);
            b.push(0x0B);
            b.push(0x05);
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst_token));
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
            guaranteed_unique,
        } => {
            if *guaranteed_unique {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*token));
                b.push(0xA7);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
            } else {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*token));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x52);
                b.push(0x04);
                b.push(BLOCKTYPE_EMPTY);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*token));
                b.push(0xA7);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x05);
                let byte_size = 16 + (fields.len() as i32) * 8;
                b.push(0x41);
                write_i32_leb(b, byte_size);
                b.push(0x10);
                write_u32_leb(b, ctx.rt.alloc);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x0B);
            }
            emit_init_con_fields(ctx, b, *tag, fields);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Dup { src } => {
            let src_ty = ctx.vreg_types.get(*src).copied();
            if src_ty.is_none_or(ValType::may_be_heap_ptr) {
                let s = ctx.local_of(*src);
                let known_heap_ptr = matches!(
                    src_ty,
                    Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
                );
                if known_heap_ptr {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.dup);
                } else {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x83); // i64.and
                    b.push(0x50); // i64.eqz
                    b.push(0x04); // if
                    b.push(0x40); // void
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.dup);
                    b.push(0x0B); // end
                }
            }
        }
        SsaInst::Drop { src } => {
            let src_ty = ctx.vreg_types.get(*src).copied();
            if src_ty.is_none_or(ValType::may_be_heap_ptr) {
                let s = ctx.local_of(*src);
                let known_heap_ptr = matches!(
                    src_ty,
                    Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
                );
                if known_heap_ptr {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.drop);
                } else {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x83); // i64.and
                    b.push(0x50); // i64.eqz
                    b.push(0x04); // if
                    b.push(0x40); // void
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.drop);
                    b.push(0x0B); // end
                }
            }
        }
        SsaInst::LoadTag { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0xAC);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::LoadField { dst, src, index } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x29);
            write_u32_leb(b, 3);
            write_u32_leb(b, (16 + index * 8) as u32);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::StoreField {
            obj,
            byte_offset,
            val,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*obj));
            b.push(0xA7);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, *byte_offset as u32);
        }
        SsaInst::MakeImmortal { obj } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*obj));
            b.push(0xA7);
            b.push(0x41);
            write_i32_leb(b, i32::MAX);
            if ctx.is_mt {
                push_atomic_store_i32(b, 0);
            } else {
                b.push(0x36);
                write_u32_leb(b, 2);
                write_u32_leb(b, 0);
            }
        }
        SsaInst::Call { dst, func, args } => {
            let idx = ctx
                .fn_lookup
                .get(func)
                .map(|m| m.wasm_idx)
                .ok_or_else(|| LowerError::new(format!("unknown function '{func}'")))?;
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
            }
            b.push(0x10);
            write_u32_leb(b, idx);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::MakeClosure {
            dst,
            func,
            captures,
        } => {
            if captures.is_empty()
                && let Some(&addr) = ctx.closure_addrs.get(func)
            {
                b.push(0x42);
                write_i64_leb(b, i64::from(addr));
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            let meta = ctx
                .fn_lookup
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let fn_id = meta
                .adapter_idx
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let total_arity = meta.arity as i32;
            let byte_size = 32 + (captures.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            // rc=1, tag=TAG_CLOSURE, cap_count, total_arity, fn_id
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_CLOSURE);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, captures.len() as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, total_arity);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, fn_id as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            let step_fn_id = if func.starts_with("__tramp_k_") && meta.step_id >= 0 {
                meta.step_id | 0x4000_0000
            } else {
                meta.step_id
            };
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, step_fn_id);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            for (idx, c) in captures.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*c));
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, (32 + idx * 8) as u32);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::MakeBounceClosure {
            dst,
            func,
            captures,
        } => {
            let meta = ctx
                .fn_lookup
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown bounce target '{func}'")))?;
            let bounce_id = meta
                .bounce_adapter_idx
                .ok_or_else(|| LowerError::new(format!("unknown bounce target '{func}'")))?;
            let mut non_ptr_mask: i32 = 0;
            for (i, c) in captures.iter().enumerate() {
                if i < 32
                    && ctx
                        .vreg_types
                        .get(*c)
                        .copied()
                        .is_some_and(|t| !t.may_be_heap_ptr())
                {
                    non_ptr_mask |= 1 << i;
                }
            }
            let total_arity = non_ptr_mask;
            let byte_size = 24 + (captures.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            // rc=1, tag=TAG_TRAMP_MORE, cap_count, total_arity, fn_id=bounce_id, step_fn_id=-1
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_TRAMP_MORE as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, captures.len() as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, total_arity);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, bounce_id as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, -1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            for (idx, c) in captures.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*c));
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, (24 + idx * 8) as u32);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::AllocThunk {
            dst,
            func: thunk_fn,
            captures,
            result_traced,
        } => {
            // Single-cell layout: max(32, 24 + caps*8)
            // [0: rc=1, 4: TAG_THUNK, 8: UNFORCED(0), 12: (result_traced<<31)|cap_count, 16: table_idx(i64), 24+: caps/result]
            let meta = ctx
                .fn_lookup
                .get(thunk_fn)
                .ok_or_else(|| LowerError::new(format!("unknown thunk target '{thunk_fn}'")))?;
            let table_idx = meta.thunk_table_idx.ok_or_else(|| {
                LowerError::new(format!("missing thunk table entry for '{thunk_fn}'"))
            })?;
            let size = 32i32.max(24 + (captures.len() as i32) * 8);
            let meta_word = (u32::from(*result_traced) << 31) | (captures.len() as u32);
            b.push(0x41);
            write_i32_leb(b, size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_THUNK as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, meta_word as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x42);
            write_i64_leb(b, i64::from(table_idx));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            if captures.is_empty() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, 24);
            } else {
                for (idx, c) in captures.iter().enumerate() {
                    b.push(0x20);
                    write_u32_leb(b, ctx.tmp_i32_local);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*c));
                    b.push(0x37);
                    write_u32_leb(b, 3);
                    write_u32_leb(b, (24 + idx * 8) as u32);
                }
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Force { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            if ctx
                .vreg_types
                .get(*src)
                .copied()
                .is_none_or(ValType::may_be_heap_ptr)
                && let Some(force_fn) = ctx.extra_rt.force
            {
                b.push(0x10);
                write_u32_leb(b, force_fn);
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ExcThrow { val } => {
            let ea = ctx
                .exc_active_gl
                .ok_or_else(|| LowerError::new("missing exc_active global"))?;
            let ev = ctx
                .exc_val_gl
                .ok_or_else(|| LowerError::new("missing exc_val global"))?;
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0x24);
            write_u32_leb(b, ev);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x24);
            write_u32_leb(b, ea);
        }
        SsaInst::ExcCheck { dst } => {
            let ea = ctx
                .exc_active_gl
                .ok_or_else(|| LowerError::new("missing exc_active global"))?;
            b.push(0x23);
            write_u32_leb(b, ea);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ExcTake { dst } => {
            let ea = ctx
                .exc_active_gl
                .ok_or_else(|| LowerError::new("missing exc_active global"))?;
            let ev = ctx
                .exc_val_gl
                .ok_or_else(|| LowerError::new("missing exc_val global"))?;
            b.push(0x41);
            write_i32_leb(b, 0);
            b.push(0x24);
            write_u32_leb(b, ea);
            b.push(0x23);
            write_u32_leb(b, ev);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x24);
            write_u32_leb(b, ev);
        }
        SsaInst::ClosureFlags { dst, closure } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*closure));
            b.push(0xA7);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x45);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x42);
            write_i64_leb(b, -1);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            b.push(0xAC); // i64.extend_i32_s
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            emit_apply_closure_seq(ctx, b, *dst, *closure, args, false);
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            emit_apply_closure_seq(ctx, b, *dst, *closure, args, true);
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::ApplyBounce { dst, bounce } => {
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*bounce));
            b.push(0xA7); // i32.wrap_i64
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28); // i32.load offset=16 (bounce_id)
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            b.push(0x11); // call_indirect
            write_u32_leb(b, ctx.ty_bounce_adapter);
            write_u32_leb(b, 0);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::Builtin { dst, name, args } => match (name.as_str(), args.as_slice()) {
            ("List.length", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_length);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.reverse", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_reverse);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.range", [a0, a1]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a0));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a1));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_range);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.isEmpty", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_length);
                b.push(0x50); // i64.eqz
                b.push(0xAC); // i64.extend_i32_s
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("String.length", [s]) => {
                // [ptr + 8] as i64
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*s));
                b.push(0xA7);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            _ => {
                // Stub for host/golem-doc IR builtins (returns 0)
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
        },
        SsaInst::HostCall {
            dst,
            eff,
            op,
            import_module,
            import_name,
            args,
            arg_types,
            ret_type,
            metered,
            ..
        } => {
            let m = import_module
                .as_deref()
                .unwrap_or(ctx.default_host_module)
                .to_owned();
            let n = import_name.clone().unwrap_or_else(|| op.replace('.', "_"));
            let import_idx = ctx.host_import_indices[&(m, n)];
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            for (idx, a) in args.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
                if arg_types.get(idx).copied() == Some(ValType::HostOpaque) {
                    // Unbox [ptr + 16] raw handle (i64) when crossing host ABI
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0x29); // i64.load
                    write_u32_leb(b, 3);
                    write_u32_leb(b, 16);
                }
            }
            if *metered && ctx.metering_active {
                b.push(0x41);
                write_i32_leb(b, SCRATCH_HOST_COST_ADDR);
            }
            b.push(0x10);
            write_u32_leb(b, import_idx);
            if *ret_type == ValType::HostOpaque {
                let box_fn = ctx
                    .extra_rt
                    .box_opaque
                    .ok_or_else(|| LowerError::new("missing box_opaque helper"))?;
                let type_id = eff
                    .as_ref()
                    .and_then(|e| ctx.opaque_type_ids.get(e).copied())
                    .unwrap_or(0) as i32;
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i64_base);
                b.push(0x41);
                write_i32_leb(b, type_id);
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i64_base);
                b.push(0x10);
                write_u32_leb(b, box_fn);
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
            if *metered
                && ctx.metering_active
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                b.push(0x41);
                write_i32_leb(b, SCRATCH_HOST_COST_ADDR);
                b.push(0x29); // i64.load
                write_u32_leb(b, 3);
                write_u32_leb(b, 0);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
        }
        SsaInst::Copy { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstTaggedInt { dst, raw_bits } => {
            b.push(0x42);
            write_i64_leb(b, *raw_bits);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::TagImm63 { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x86); // i64.shl
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x84); // i64.or
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UntagImm63 { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BoxInt { dst, src } => {
            let s = ctx.local_of(*src);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x86); // i64.shl
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x51); // i64.eq
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x86); // i64.shl
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x84); // i64.or
            b.push(0x05);
            b.push(0x41);
            write_i32_leb(b, 24);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_I64 as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 0);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD); // i64.extend_i32_u
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BoxF64 { dst, src } => {
            b.push(0x41);
            write_i32_leb(b, 24);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_F64 as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 0);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD); // i64.extend_i32_u
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnboxInt { dst, src } => {
            let s = ctx.local_of(*src);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x83); // i64.and
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52); // i64.ne
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0xA7); // i32.wrap_i64
            b.push(0x29); // i64.load
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnboxF64 { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7); // i32.wrap_i64
            b.push(0x29); // i64.load
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::DecodeBits { dst, src } => {
            let s = ctx.local_of(*src);
            // if (src & 1) != 0 -> src >> 1
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x83); // i64.and
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52); // i64.ne
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x05);
            // else if src < 0x1_0000_0000 && (ptr = i32.wrap(src)) >= heap_init + 8 && (ptr & 7) == 0
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 0x1_0000_0000);
            b.push(0x53); // i64.lt_u
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0xA7); // i32.wrap_i64
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, ctx.heap_init + 8);
            b.push(0x4F); // i32.ge_u
            b.push(0x71); // i32.and
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 7);
            b.push(0x71);
            b.push(0x45); // (ptr & 7) == 0
            b.push(0x71); // i32.and
            b.push(0x04);
            b.push(VALTYPE_I64);
            // tag = [ptr + 4]
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28); // i32.load
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_I64 as i32);
            b.push(0x46); // i32.eq
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_F64 as i32);
            b.push(0x46); // i32.eq
            b.push(0x72); // i32.or
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x29); // i64.load
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x0B);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x0B);
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdSplat {
            dst, elem, scalar, ..
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*scalar));
            match elem {
                SimdElem::I8 => {
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0xFD);
                    write_u32_leb(b, 15); // i8x16.splat
                }
                SimdElem::I32 => {
                    b.push(0xA7);
                    b.push(0xFD);
                    write_u32_leb(b, 17); // i32x4.splat
                }
                SimdElem::I64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 18); // i64x2.splat
                }
                SimdElem::F64 => {
                    b.push(0xBF); // f64.reinterpret_i64
                    b.push(0xFD);
                    write_u32_leb(b, 20); // f64x2.splat
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdIota { dst, elem, .. } => {
            match elem {
                SimdElem::I64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 12); // v128.const
                    b.extend_from_slice(&0i64.to_le_bytes());
                    b.extend_from_slice(&1i64.to_le_bytes());
                }
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported wasm SimdIota {elem:?}"
                    )));
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdLoad {
            dst,
            elem,
            base_ptr,
            index,
            header_bytes,
            ..
        } => {
            emit_simd_elem_addr(ctx, b, *base_ptr, *index, *elem);
            b.push(0xFD);
            write_u32_leb(b, 0); // v128.load
            write_u32_leb(b, 0); // align=1
            write_u32_leb(b, *header_bytes);
            if *elem == SimdElem::I64 && *header_bytes == 16 {
                // Untag BoxInt elements: (lane >> 1)
                b.push(0x41);
                write_i32_leb(b, 1);
                b.push(0xFD);
                write_u32_leb(b, 204); // i64x2.shr_s
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdStore {
            elem,
            base_ptr,
            index,
            header_bytes,
            val,
            ..
        } => {
            emit_simd_elem_addr(ctx, b, *base_ptr, *index, *elem);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            if *elem == SimdElem::I64 && *header_bytes == 16 {
                // Tag BoxInt elements: (lane << 1) | 1
                b.push(0x41);
                write_i32_leb(b, 1);
                b.push(0xFD);
                write_u32_leb(b, 203); // i64x2.shl
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0xFD);
                write_u32_leb(b, 18); // i64x2.splat
                b.push(0xFD);
                write_u32_leb(b, 80); // v128.or
            }
            b.push(0xFD);
            write_u32_leb(b, 11); // v128.store
            write_u32_leb(b, 0); // align=1
            write_u32_leb(b, *header_bytes);
        }
        SsaInst::SimdBinOp {
            dst,
            elem,
            op,
            lhs,
            rhs,
            ..
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*lhs));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*rhs));
            let opcode: u32 = match (elem, op) {
                (_, SimdBinOpKind::BitAnd) => 78, // v128.and
                (_, SimdBinOpKind::BitOr) => 80,  // v128.or
                (_, SimdBinOpKind::BitXor) => 81, // v128.xor
                (SimdElem::I8, SimdBinOpKind::Add) => 110,
                (SimdElem::I8, SimdBinOpKind::Sub) => 113,
                (SimdElem::I32, SimdBinOpKind::Add) => 174,
                (SimdElem::I32, SimdBinOpKind::Sub) => 177,
                (SimdElem::I32, SimdBinOpKind::Mul) => 181,
                (SimdElem::I64, SimdBinOpKind::Add) => 206,
                (SimdElem::I64, SimdBinOpKind::Sub) => 209,
                (SimdElem::I64, SimdBinOpKind::Mul) => 213,
                (SimdElem::F64, SimdBinOpKind::FAdd) => 240,
                (SimdElem::F64, SimdBinOpKind::FSub) => 241,
                (SimdElem::F64, SimdBinOpKind::FMul) => 242,
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported wasm SimdBinOp {elem:?} {op:?}"
                    )));
                }
            };
            b.push(0xFD);
            write_u32_leb(b, opcode);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdReduce {
            dst, elem, op, vec, ..
        } => {
            let vloc = ctx.local_of(*vec);
            match elem {
                SimdElem::I64 => {
                    b.push(0x20);
                    write_u32_leb(b, vloc);
                    b.push(0xFD);
                    write_u32_leb(b, 29); // i64x2.extract_lane
                    b.push(0);
                    b.push(0x20);
                    write_u32_leb(b, vloc);
                    b.push(0xFD);
                    write_u32_leb(b, 29);
                    b.push(1);
                    b.push(match op {
                        SimdReduceKind::Add => 0x7C,    // i64.add
                        SimdReduceKind::BitAnd => 0x83, // i64.and
                        SimdReduceKind::BitOr => 0x84,  // i64.or
                        SimdReduceKind::BitXor => 0x85, // i64.xor
                    });
                }
                SimdElem::I32 => {
                    for lane in 0u8..4 {
                        b.push(0x20);
                        write_u32_leb(b, vloc);
                        b.push(0xFD);
                        write_u32_leb(b, 27); // i32x4.extract_lane
                        b.push(lane);
                        if lane > 0 {
                            b.push(match op {
                                SimdReduceKind::Add => 0x6A,
                                SimdReduceKind::BitAnd => 0x71,
                                SimdReduceKind::BitOr => 0x72,
                                SimdReduceKind::BitXor => 0x73,
                            });
                        }
                    }
                    b.push(0xAC); // i64.extend_i32_s
                }
                SimdElem::I8 => {
                    for lane in 0u8..16 {
                        b.push(0x20);
                        write_u32_leb(b, vloc);
                        b.push(0xFD);
                        write_u32_leb(b, 22); // i8x16.extract_lane_u
                        b.push(lane);
                        if lane > 0 {
                            b.push(match op {
                                SimdReduceKind::Add => 0x6A,
                                SimdReduceKind::BitAnd => 0x71,
                                SimdReduceKind::BitOr => 0x72,
                                SimdReduceKind::BitXor => 0x73,
                            });
                        }
                    }
                    if *op == SimdReduceKind::Add {
                        b.push(0x41);
                        write_i32_leb(b, 0xFF);
                        b.push(0x71);
                    }
                    b.push(0xAD); // i64.extend_i32_u
                }
                SimdElem::F64 => {
                    return Err(LowerError::new("unsupported wasm SimdReduce for F64"));
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdExtractLane {
            dst,
            elem,
            vec,
            lane,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*vec));
            match elem {
                SimdElem::I8 => {
                    b.push(0xFD);
                    write_u32_leb(b, 22);
                    b.push(*lane);
                    b.push(0xAD);
                }
                SimdElem::I32 => {
                    b.push(0xFD);
                    write_u32_leb(b, 27);
                    b.push(*lane);
                    b.push(0xAC);
                }
                SimdElem::I64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 29);
                    b.push(*lane);
                }
                SimdElem::F64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 33);
                    b.push(*lane);
                    b.push(0xBD); // i64.reinterpret_f64
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
    }
    Ok(())
}

fn emit_simd_elem_addr(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    base_ptr: VReg,
    index: VReg,
    elem: SimdElem,
) {
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(base_ptr));
    b.push(0xA7); // i32.wrap_i64
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(index));
    b.push(0xA7);
    match elem {
        SimdElem::I64 | SimdElem::F64 => {
            b.push(0x41);
            write_i32_leb(b, 3);
            b.push(0x74); // i32.shl
        }
        SimdElem::I32 => {
            b.push(0x41);
            write_i32_leb(b, 2);
            b.push(0x74);
        }
        SimdElem::I8 => {}
    }
    b.push(0x6A); // i32.add
}

fn simd_block_lane_cost(bb: &mimoid_ir::mssa::SsaBlock) -> i64 {
    for inst in &bb.insts {
        match inst {
            SsaInst::SimdLoad { width, elem, .. }
            | SsaInst::SimdStore { width, elem, .. }
            | SsaInst::SimdBinOp { width, elem, .. }
            | SsaInst::SimdSplat { width, elem, .. }
            | SsaInst::SimdIota { width, elem, .. } => {
                return match (width, elem) {
                    (SimdWidth::W128, SimdElem::I64 | SimdElem::F64) => 2,
                    (SimdWidth::W128, SimdElem::I32) => 4,
                    (SimdWidth::W128, SimdElem::I8) => 16,
                    (SimdWidth::W256, SimdElem::I64 | SimdElem::F64) => 4,
                    (SimdWidth::W256, SimdElem::I32) => 8,
                    (SimdWidth::W256, SimdElem::I8) => 32,
                };
            }
            _ => {}
        }
    }
    1
}

fn emit_init_con_fields(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, tag: u32, fields: &[VReg]) {
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, tag as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, fields.len() as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    let mut ptr_mask: u32 = 0;
    if tag != TAG_TRAMP_MORE && tag != TAG_TRAMP_DONE {
        for (idx, f) in fields.iter().enumerate() {
            if idx < 32
                && ctx
                    .vreg_types
                    .get(*f)
                    .copied()
                    .is_some_and(ValType::trace_in_ptr_mask)
            {
                ptr_mask |= 1u32 << idx;
            }
        }
    }
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, ptr_mask as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    for (idx, f) in fields.iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, ctx.tmp_i32_local);
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*f));
        b.push(0x37);
        write_u32_leb(b, 3);
        write_u32_leb(b, (16 + idx * 8) as u32);
    }
}

fn emit_term(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    cur_bb: usize,
    term: &SsaTerm,
    loop_depth: Option<u32>,
) -> Result<(), LowerError> {
    match term {
        SsaTerm::Return { val } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            if let (Some(gl_sp), Some(sp_save)) = (ctx.gl_local_sp, ctx.local_sp_save) {
                b.push(0x20);
                write_u32_leb(b, sp_save);
                b.push(0x24);
                write_u32_leb(b, gl_sp);
            }
            b.push(0x0F);
        }
        SsaTerm::TailCall { func: callee, args } => {
            let idx = ctx
                .fn_lookup
                .get(callee)
                .map(|m| m.wasm_idx)
                .ok_or_else(|| LowerError::new(format!("unknown tail callee '{callee}'")))?;
            if let Some(consume_fn) = ctx.extra_rt.consume_fuel {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            if let (Some(gl_sp), Some(sp_save)) = (ctx.gl_local_sp, ctx.local_sp_save) {
                b.push(0x20);
                write_u32_leb(b, sp_save);
                b.push(0x24);
                write_u32_leb(b, gl_sp);
            }
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
            }
            match ctx.tail_mode {
                TailCallMode::ReturnCall => {
                    b.push(0x12);
                    write_u32_leb(b, idx);
                }
                TailCallMode::PlainCall => {
                    b.push(0x10);
                    write_u32_leb(b, idx);
                    b.push(0x0F);
                }
            }
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            if let Some(consume_fn) = ctx.extra_rt.consume_fuel {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*closure));
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.apply1);
            }
            if let (Some(gl_sp), Some(sp_save)) = (ctx.gl_local_sp, ctx.local_sp_save) {
                b.push(0x20);
                write_u32_leb(b, sp_save);
                b.push(0x24);
                write_u32_leb(b, gl_sp);
            }
            b.push(0x0F);
        }
        SsaTerm::Br { target, args } => {
            let depth = loop_depth.ok_or_else(|| LowerError::new("Br in single-block fn"))?;
            if *target <= cur_bb
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                let cost = simd_block_lane_cost(&func.blocks[cur_bb]);
                b.push(0x42);
                write_i64_leb(b, cost);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            emit_branch_assign(ctx, b, func, *target, args);
            b.push(0x0C);
            write_u32_leb(b, depth);
        }
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let depth = loop_depth.ok_or_else(|| LowerError::new("CondBr in single-block fn"))?;
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*cond));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            if *then_target <= cur_bb
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            emit_branch_assign(ctx, b, func, *then_target, then_args);
            b.push(0x05);
            if *else_target <= cur_bb
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            emit_branch_assign(ctx, b, func, *else_target, else_args);
            b.push(0x0B);
            b.push(0x0C);
            write_u32_leb(b, depth);
        }
        SsaTerm::Trap => {
            b.push(0x00);
        }
    }
    Ok(())
}

fn emit_branch_assign(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
) {
    emit_edge_args(ctx, b, func, target, args);
    b.push(0x41);
    write_i32_leb(b, target as i32);
    b.push(0x21);
    write_u32_leb(b, ctx.pc_local);
}

fn emit_edge_args(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
) {
    let target_params = &func.blocks[target].params;
    for (i, a) in args.iter().enumerate() {
        let is_simd = matches!(
            func.vreg_types.get(target_params[i]),
            Some(ValType::Simd128 | ValType::Simd256)
        );
        let tmp = if is_simd {
            ctx.tmp_v128_base + i as u32
        } else {
            ctx.tmp_i64_base + i as u32
        };
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*a));
        b.push(0x21);
        write_u32_leb(b, tmp);
    }
    for (i, param) in target_params.iter().enumerate() {
        let is_simd = matches!(
            func.vreg_types.get(*param),
            Some(ValType::Simd128 | ValType::Simd256)
        );
        let tmp = if is_simd {
            ctx.tmp_v128_base + i as u32
        } else {
            ctx.tmp_i64_base + i as u32
        };
        b.push(0x20);
        write_u32_leb(b, tmp);
        b.push(0x21);
        write_u32_leb(b, ctx.local_of(*param));
    }
}

enum EntrySink {
    WasiP1 {
        fd_write: u32,
        proc_exit: u32,
    },
    Component {
        get_stdout: u32,
        write_flush: u32,
        drop_stream: u32,
    },
}

fn build_wasip1_start(main_fn: Option<u32>, exc_active_gl: Option<u32>) -> Vec<u8> {
    build_entry_func(
        main_fn,
        exc_active_gl,
        EntrySink::WasiP1 {
            fd_write: 0,
            proc_exit: 1,
        },
    )
}

fn build_wasip2_run(main_fn: Option<u32>, exc_active_gl: Option<u32>) -> Vec<u8> {
    build_entry_func(
        main_fn,
        exc_active_gl,
        EntrySink::Component {
            get_stdout: 0,
            write_flush: 1,
            drop_stream: 2,
        },
    )
}

fn build_entry_func(main_fn: Option<u32>, exc_active_gl: Option<u32>, sink: EntrySink) -> Vec<u8> {
    // locals: 0=val(i64), 1=u(i64), 2=ptr(i32), 3=len(i32), 4=is_neg(i32), 5=pos(i32), 6=stream(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 5);
    b.push(VALTYPE_I32);

    if let Some(main_idx) = main_fn {
        if let EntrySink::Component { get_stdout, .. } = sink {
            b.push(0x10);
            write_u32_leb(&mut b, get_stdout);
            b.push(0x21);
            write_u32_leb(&mut b, 6);
        }

        b.push(0x10);
        write_u32_leb(&mut b, main_idx);
        b.push(0x21);
        write_u32_leb(&mut b, 0);

        if let Some(ea) = exc_active_gl {
            b.push(0x23);
            write_u32_leb(&mut b, ea);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x00); // unreachable trap on uncaught exception
            b.push(0x0B);
        }

        // Check whether val is an aligned heap TAG_STRING pointer.
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, DATA_BASE as i64);
        b.push(0x59); // i64.ge_s
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, i32::MAX as i64);
        b.push(0x57); // i64.le_s
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 12);
        b.push(0x6A);
        b.push(0x23);
        write_u32_leb(&mut b, 0); // global.get $heap_ptr
        b.push(0x4D); // i32.le_u
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71);
        b.push(0x45);
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_STRING);
        b.push(0x46); // i32.eq
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);

        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // String branch: ptr = local[2] + 16, len = [local[2] + 8], mem[63] = '\n'
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x21);
        write_u32_leb(&mut b, 3);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 16);
        b.push(0x6A);
        b.push(0x21);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 63);
        b.push(0x41);
        write_i32_leb(&mut b, 10);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        match sink {
            EntrySink::WasiP1 { fd_write, .. } => {
                emit_store_i32(&mut b, 0, 2);
                emit_store_i32(&mut b, 4, 3);
                b.push(0x41);
                write_i32_leb(&mut b, 8);
                b.push(0x41);
                write_i32_leb(&mut b, 63);
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 0);
                b.push(0x41);
                write_i32_leb(&mut b, 12);
                b.push(0x41);
                write_i32_leb(&mut b, 1);
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 0);
                emit_fd_write_call(&mut b, fd_write, 2);
            }
            EntrySink::Component { write_flush, .. } => {
                b.push(0x20);
                write_u32_leb(&mut b, 3);
                b.push(0x41);
                write_i32_leb(&mut b, 0);
                b.push(0x4A); // i32.gt_s
                b.push(0x04);
                b.push(BLOCKTYPE_EMPTY);
                emit_p2_write_flush(&mut b, write_flush, 6, 2, 3);
                b.push(0x0B);
                b.push(0x20);
                write_u32_leb(&mut b, 6);
                b.push(0x41);
                write_i32_leb(&mut b, 63);
                b.push(0x41);
                write_i32_leb(&mut b, 1);
                b.push(0x41);
                write_i32_leb(&mut b, 0);
                b.push(0x10);
                write_u32_leb(&mut b, write_flush);
            }
        }
        b.push(0x05);
        // Integer decimal branch: mem[127] = '\n', write digits backwards from 127
        b.push(0x41);
        write_i32_leb(&mut b, 127);
        b.push(0x41);
        write_i32_leb(&mut b, 10);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        b.push(0x41);
        write_i32_leb(&mut b, 127);
        b.push(0x21);
        write_u32_leb(&mut b, 5);

        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x53); // i64.lt_s
        b.push(0x22);
        write_u32_leb(&mut b, 4);
        b.push(0x04);
        b.push(VALTYPE_I64);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x7D); // i64.sub
        b.push(0x05);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x21);
        write_u32_leb(&mut b, 1);

        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(&mut b, 5);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 10);
        b.push(0x82); // i64.rem_u
        b.push(0xA7);
        b.push(0x41);
        write_i32_leb(&mut b, 48);
        b.push(0x6A);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);

        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 10);
        b.push(0x80); // i64.div_u
        b.push(0x22);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x52); // i64.ne
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 45); // '-'
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);

        // ptr = pos, len = 128 - pos
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x21);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 128);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x6B);
        b.push(0x21);
        write_u32_leb(&mut b, 3);

        match sink {
            EntrySink::WasiP1 { fd_write, .. } => {
                emit_store_i32(&mut b, 0, 2);
                emit_store_i32(&mut b, 4, 3);
                emit_fd_write_call(&mut b, fd_write, 1);
            }
            EntrySink::Component { write_flush, .. } => {
                emit_p2_write_flush(&mut b, write_flush, 6, 2, 3);
            }
        }
        b.push(0x0B);

        if let EntrySink::Component { drop_stream, .. } = sink {
            b.push(0x20);
            write_u32_leb(&mut b, 6);
            b.push(0x10);
            write_u32_leb(&mut b, drop_stream);
        }
    }

    match sink {
        EntrySink::WasiP1 { proc_exit, .. } => {
            b.push(0x41);
            write_i32_leb(&mut b, 0);
            b.push(0x10);
            write_u32_leb(&mut b, proc_exit);
        }
        EntrySink::Component { .. } => {
            b.push(0x41);
            write_i32_leb(&mut b, 0);
        }
    }
    b.push(0x0B);
    b
}

fn emit_store_i32(b: &mut Vec<u8>, addr: i32, local_idx: u32) {
    b.push(0x41);
    write_i32_leb(b, addr);
    b.push(0x20);
    write_u32_leb(b, local_idx);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
}

fn emit_fd_write_call(b: &mut Vec<u8>, fd_write: u32, iov_count: i32) {
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x41);
    write_i32_leb(b, iov_count);
    b.push(0x41);
    write_i32_leb(b, 16);
    b.push(0x10);
    write_u32_leb(b, fd_write);
    b.push(0x1A); // drop
}

fn emit_p2_write_flush(
    b: &mut Vec<u8>,
    write_flush: u32,
    stream_local: u32,
    ptr_local: u32,
    len_local: u32,
) {
    b.push(0x20);
    write_u32_leb(b, stream_local);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x20);
    write_u32_leb(b, len_local);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x10);
    write_u32_leb(b, write_flush);
}

fn read_u32_leb_slice(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let mut res = 0u32;
    let mut shift = 0u32;
    loop {
        let b = *bytes.get(*pos)?;
        *pos += 1;
        if shift >= 35 {
            return None;
        }
        res |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Some(res);
        }
        shift += 7;
    }
}

fn read_str_slice<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<&'a str> {
    let len = read_u32_leb_slice(bytes, pos)? as usize;
    let end = pos.checked_add(len)?;
    let slice = bytes.get(*pos..end)?;
    *pos = end;
    std::str::from_utf8(slice).ok()
}

fn skip_wasm_limits(bytes: &[u8], pos: &mut usize) -> Option<()> {
    let flags = *bytes.get(*pos)?;
    *pos += 1;
    let _min = read_u32_leb_slice(bytes, pos)?;
    if (flags & 0x01) != 0 {
        let _max = read_u32_leb_slice(bytes, pos)?;
    }
    Some(())
}

fn count_imported_funcs(payload: &[u8]) -> usize {
    let mut pos = 0usize;
    let Some(count) = read_u32_leb_slice(payload, &mut pos) else {
        return 0;
    };
    let mut imported_funcs = 0usize;
    for _ in 0..count {
        if read_str_slice(payload, &mut pos).is_none()
            || read_str_slice(payload, &mut pos).is_none()
        {
            break;
        }
        let Some(&kind) = payload.get(pos) else {
            break;
        };
        pos += 1;
        match kind {
            0x00 => {
                if read_u32_leb_slice(payload, &mut pos).is_none() {
                    break;
                }
                imported_funcs += 1;
            }
            0x01 => {
                if payload.get(pos).is_none() {
                    break;
                }
                pos += 1;
                if skip_wasm_limits(payload, &mut pos).is_none() {
                    break;
                }
            }
            0x02 => {
                if skip_wasm_limits(payload, &mut pos).is_none() {
                    break;
                }
            }
            0x03 => {
                if pos.checked_add(2).is_none_or(|end| end > payload.len()) {
                    break;
                }
                pos += 2;
            }
            _ => break,
        }
    }
    imported_funcs
}

/// Inspects an emitted WebAssembly module or component binary for section and `Code` function sizes.
#[must_use]
pub fn inspect_wasm_sizes(bytes: &[u8]) -> WasmSizeSummary {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return WasmSizeSummary::default();
    }
    let is_core_wasm = bytes[4..8] == [1, 0, 0, 0];
    let mut pos = 8usize;
    let mut sections = Vec::new();
    let mut imported_funcs = 0usize;
    let mut code_funcs = 0usize;
    let mut code_body_bytes = 0usize;
    let mut func_sizes = Vec::new();
    let mut abi_custom_section_bytes = 0usize;

    while pos < bytes.len() {
        let sec_start = pos;
        let id = bytes[pos];
        pos += 1;
        let Some(payload_len) = read_u32_leb_slice(bytes, &mut pos) else {
            break;
        };
        let Some(payload_end) = pos.checked_add(payload_len as usize) else {
            break;
        };
        if payload_end > bytes.len() {
            break;
        }
        let payload = &bytes[pos..payload_end];
        let sec_bytes = payload_end - sec_start;
        pos = payload_end;

        let name = if id == 0 {
            let mut p = 0usize;
            let custom_name = read_str_slice(payload, &mut p).unwrap_or("?");
            if custom_name == "mimoid.abi.v1" {
                abi_custom_section_bytes = abi_custom_section_bytes.saturating_add(sec_bytes);
            }
            format!("Custom({custom_name})")
        } else if is_core_wasm {
            match id {
                1 => "Type".to_owned(),
                2 => {
                    imported_funcs = count_imported_funcs(payload);
                    "Import".to_owned()
                }
                3 => "Function".to_owned(),
                4 => "Table".to_owned(),
                5 => "Memory".to_owned(),
                6 => "Global".to_owned(),
                7 => "Export".to_owned(),
                8 => "Start".to_owned(),
                9 => "Element".to_owned(),
                10 => {
                    let mut cp = 0usize;
                    if let Some(cnt) = read_u32_leb_slice(payload, &mut cp) {
                        code_funcs = cnt as usize;
                        for idx in 0..code_funcs {
                            let Some(body_len) = read_u32_leb_slice(payload, &mut cp) else {
                                break;
                            };
                            let b_len = body_len as usize;
                            code_body_bytes = code_body_bytes.saturating_add(b_len);
                            func_sizes.push(WasmFuncSize {
                                index: imported_funcs + idx,
                                bytes: b_len,
                            });
                            let Some(next_cp) = cp.checked_add(b_len) else {
                                break;
                            };
                            if next_cp > payload.len() {
                                break;
                            }
                            cp = next_cp;
                        }
                    }
                    "Code".to_owned()
                }
                11 => "Data".to_owned(),
                12 => "DataCount".to_owned(),
                _ => format!("Section({id})"),
            }
        } else {
            match id {
                1 => {
                    if code_funcs == 0 && payload.len() >= 8 && &payload[0..4] == b"\0asm" {
                        let inner = inspect_wasm_sizes(payload);
                        if inner.code_funcs > 0 {
                            code_funcs = inner.code_funcs;
                            code_body_bytes = inner.code_body_bytes;
                            func_sizes = inner.top_funcs;
                        }
                    }
                    "CoreModule".to_owned()
                }
                2 => "CoreInstance".to_owned(),
                3 => "CoreType".to_owned(),
                4 => "Component".to_owned(),
                5 => "Instance".to_owned(),
                6 => "Alias".to_owned(),
                7 => "Type".to_owned(),
                8 => "Canon".to_owned(),
                9 => "Start".to_owned(),
                10 => "Import".to_owned(),
                11 => "Export".to_owned(),
                _ => format!("Section({id})"),
            }
        };

        sections.push(WasmSectionSize {
            id,
            name,
            bytes: sec_bytes,
        });
    }

    func_sizes.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.index.cmp(&b.index)));
    func_sizes.truncate(10);

    WasmSizeSummary {
        sections,
        code_funcs,
        code_body_bytes,
        top_funcs: func_sizes,
        abi_custom_section_bytes,
    }
}
