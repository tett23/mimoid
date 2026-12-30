use crate::NativeCodeMetrics;
use crate::TargetTriple;
use crate::mcore::CoreProgram;
use crate::mssa::{SsaInst, SsaProgram, SsaTerm};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Non-panicking monotonic timer wrapper safe on `wasm32-unknown-unknown`.
#[derive(Debug, Clone, Copy)]
pub struct ProfileTimer {
    #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
    start: std::time::Instant,
}

impl ProfileTimer {
    /// Starts a compile-time measurement timer.
    #[inline]
    #[must_use]
    pub fn start() -> Self {
        Self {
            #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
            start: std::time::Instant::now(),
        }
    }

    /// Returns elapsed microseconds since `start()`, or `0` on non-WASI `wasm32`.
    #[inline]
    #[must_use]
    pub fn elapsed_us(&self) -> u64 {
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            self.start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
        }
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            0
        }
    }
}

/// Measures `f` into `slot` only when `slot` is `Some`.
#[inline]
pub fn measure_slot_us<R>(slot: Option<&mut u64>, f: impl FnOnce() -> R) -> R {
    let timer = slot.as_ref().map(|_| ProfileTimer::start());
    let out = f();
    if let (Some(s), Some(t)) = (slot, timer) {
        *s = s.saturating_add(t.elapsed_us());
    }
    out
}

/// Per-pass compilation timings in microseconds (`us`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassTimingUs {
    pub frontend_decode_us: u64,
    pub lower_frontend_core_us: u64,
    pub specialize_typeclasses_us: u64,
    pub lower_algebraic_effects_us: u64,
    pub thunk_transforms_us: u64,
    pub simplify_core_us: u64,
    pub erase_dependent_args_us: u64,
    pub prune_unreachable_funcs_us: u64,
    pub rewrite_non_tail_recursion_us: u64,
    pub ssa_lower_func_us: u64,
    pub if_convert_diamonds_us: u64,
    pub licm_ssa_us: u64,
    pub cse_ssa_us: u64,
    pub infer_vreg_types_us: u64,
    pub lower_trampolines_us: u64,
    pub insert_shared_dups_us: u64,
    pub analyze_uniqueness_us: u64,
    pub vectorize_loops_ssa_us: u64,
    pub analyze_local_allocs_us: u64,
    pub compact_cfg_us: u64,
    pub ir_dumps_us: u64,
    pub abi_manifest_us: u64,
    pub backend_codegen_us: u64,
    pub total_us: u64,
}

/// Function and instruction counts for one IR function category.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IrCategoryStats {
    pub funcs: usize,
    pub insts: usize,
    pub terms: usize,
}

impl IrCategoryStats {
    /// Total SSA operations (`insts + terms`).
    #[must_use]
    pub const fn total_ops(&self) -> usize {
        self.insts + self.terms
    }
}

/// IR density and instruction-kind summary after `mcore` and `mssa` lowering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IrProfileSummary {
    pub core_funcs: usize,
    pub ssa_funcs: usize,
    pub ssa_blocks: usize,
    pub ssa_insts: usize,
    pub ssa_terms: usize,
    pub regular: IrCategoryStats,
    pub direct_rec: IrCategoryStats,
    pub cps_tramp: IrCategoryStats,
    pub inst_counts: BTreeMap<String, usize>,
    pub term_counts: BTreeMap<String, usize>,
}

/// Byte size of a single WebAssembly section (header + payload).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WasmSectionSize {
    pub id: u8,
    pub name: String,
    pub bytes: usize,
}

/// Body byte size of a single WebAssembly `Code` section function.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WasmFuncSize {
    pub index: usize,
    pub bytes: usize,
}

/// Aggregated size metrics parsed from an emitted WebAssembly binary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WasmSizeSummary {
    pub sections: Vec<WasmSectionSize>,
    pub code_funcs: usize,
    pub code_body_bytes: usize,
    pub top_funcs: Vec<WasmFuncSize>,
    pub abi_custom_section_bytes: usize,
}

/// Symbol count and `.text` byte count for one native symbol category.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeSymbolCategoryStats {
    pub symbols: usize,
    pub bytes: usize,
}

/// Six-way classification of native `.text` symbols.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeSymbolCategories {
    pub runtime_or_entry: NativeSymbolCategoryStats,
    pub thunk: NativeSymbolCategoryStats,
    pub adapter: NativeSymbolCategoryStats,
    pub direct_rec: NativeSymbolCategoryStats,
    pub cps_tramp: NativeSymbolCategoryStats,
    pub user: NativeSymbolCategoryStats,
}

/// Native object `.text` / `.rodata` / `.data` and symbol breakdown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeArtifactProfile {
    pub text_bytes: usize,
    pub rodata_bytes: usize,
    pub data_bytes: usize,
    pub total_symbols: usize,
    pub aarch64_metrics: Option<NativeCodeMetrics>,
    pub categories: NativeSymbolCategories,
}

/// Binary artifact size breakdown for Wasm or Native targets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtifactSizeBreakdown {
    pub total_bytes: usize,
    pub wasm_sections: Vec<WasmSectionSize>,
    pub wasm_code_funcs: usize,
    pub wasm_code_body_bytes: usize,
    pub wasm_top_funcs: Vec<WasmFuncSize>,
    pub abi_custom_section_bytes: usize,
    pub abi_exports: usize,
    pub abi_ctors: usize,
    pub native: Option<NativeArtifactProfile>,
}

/// Complete opt-in compile pipeline, IR density, and artifact size profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompileProfile {
    pub target: TargetTriple,
    pub timings_us: PassTimingUs,
    pub ir: IrProfileSummary,
    pub artifact: ArtifactSizeBreakdown,
}

pub fn summarize_ir(core: &CoreProgram, ssa: &SsaProgram) -> IrProfileSummary {
    let mut summary = IrProfileSummary {
        core_funcs: core.funcs.len(),
        ssa_funcs: ssa.funcs.len(),
        ..IrProfileSummary::default()
    };

    for func in &ssa.funcs {
        let mut fn_insts = 0usize;
        let mut fn_terms = 0usize;
        summary.ssa_blocks += func.blocks.len();

        for bb in &func.blocks {
            fn_insts += bb.insts.len();
            fn_terms += 1;
            for inst in &bb.insts {
                *summary
                    .inst_counts
                    .entry(ssa_inst_kind_name(inst).to_owned())
                    .or_insert(0) += 1;
            }
            *summary
                .term_counts
                .entry(ssa_term_kind_name(&bb.term).to_owned())
                .or_insert(0) += 1;
        }

        summary.ssa_insts += fn_insts;
        summary.ssa_terms += fn_terms;

        let cat = if func.name.ends_with("__1direct") {
            &mut summary.direct_rec
        } else if func.name.ends_with("__1cps")
            || func.name.contains("__tramp_")
            || func.name.contains("__1tramp_")
        {
            &mut summary.cps_tramp
        } else {
            &mut summary.regular
        };
        cat.funcs += 1;
        cat.insts += fn_insts;
        cat.terms += fn_terms;
    }

    summary
}

const fn ssa_inst_kind_name(inst: &SsaInst) -> &'static str {
    match inst {
        SsaInst::ConstInt { .. } => "ConstInt",
        SsaInst::ConstBool { .. } => "ConstBool",
        SsaInst::ConstStr { .. } => "ConstStr",
        SsaInst::CafRef { .. } => "CafRef",
        SsaInst::HostOpaqueLit { .. } => "HostOpaqueLit",
        SsaInst::BigIntLit { .. } => "BigIntLit",
        SsaInst::ConstFloat { .. } => "ConstFloat",
        SsaInst::TriOp { .. } => "TriOp",
        SsaInst::BytesCopy { .. } => "BytesCopy",
        SsaInst::BytesFill { .. } => "BytesFill",
        SsaInst::BinOp { .. } => "BinOp",
        SsaInst::UnOp { .. } => "UnOp",
        SsaInst::Select { .. } => "Select",
        SsaInst::AllocCon { .. } => "AllocCon",
        SsaInst::DropReuse { .. } => "DropReuse",
        SsaInst::AllocReuse { .. } => "AllocReuse",
        SsaInst::Dup { .. } => "Dup",
        SsaInst::Drop { .. } => "Drop",
        SsaInst::LoadTag { .. } => "LoadTag",
        SsaInst::LoadField { .. } => "LoadField",
        SsaInst::StoreField { .. } => "StoreField",
        SsaInst::MakeImmortal { .. } => "MakeImmortal",
        SsaInst::MakeCyclic { .. } => "MakeCyclic",
        SsaInst::AllocThunk { .. } => "AllocThunk",
        SsaInst::Force { .. } => "Force",
        SsaInst::ThunkYield { .. } => "ThunkYield",
        SsaInst::ExcThrow { .. } => "ExcThrow",
        SsaInst::ExcCheck { .. } => "ExcCheck",
        SsaInst::ExcTake { .. } => "ExcTake",
        SsaInst::Safepoint => "Safepoint",
        SsaInst::Call { .. } => "Call",
        SsaInst::MakeClosure { .. } => "MakeClosure",
        SsaInst::MakeBounceClosure { .. } => "MakeBounceClosure",
        SsaInst::ClosureFlags { .. } => "ClosureFlags",
        SsaInst::ApplyClosure { .. } => "ApplyClosure",
        SsaInst::ApplyClosureStep { .. } => "ApplyClosureStep",
        SsaInst::ApplyBounce { .. } => "ApplyBounce",
        SsaInst::Builtin { .. } => "Builtin",
        SsaInst::HostCall { .. } => "HostCall",
        SsaInst::Copy { .. } => "Copy",
        SsaInst::BoxInt { .. } => "BoxInt",
        SsaInst::BoxF64 { .. } => "BoxF64",
        SsaInst::UnboxInt { .. } => "UnboxInt",
        SsaInst::UnboxF64 { .. } => "UnboxF64",
        SsaInst::DecodeBits { .. } => "DecodeBits",
        SsaInst::ConstTaggedInt { .. } => "ConstTaggedInt",
        SsaInst::TagImm63 { .. } => "TagImm63",
        SsaInst::UntagImm63 { .. } => "UntagImm63",
        SsaInst::SimdSplat { .. } => "SimdSplat",
        SsaInst::SimdIota { .. } => "SimdIota",
        SsaInst::SimdLoad { .. } => "SimdLoad",
        SsaInst::SimdStore { .. } => "SimdStore",
        SsaInst::SimdBinOp { .. } => "SimdBinOp",
        SsaInst::SimdReduce { .. } => "SimdReduce",
        SsaInst::SimdExtractLane { .. } => "SimdExtractLane",
    }
}

const fn ssa_term_kind_name(term: &SsaTerm) -> &'static str {
    match term {
        SsaTerm::Br { .. } => "Br",
        SsaTerm::CondBr { .. } => "CondBr",
        SsaTerm::TailCall { .. } => "TailCall",
        SsaTerm::TailApplyClosure { .. } => "TailApplyClosure",
        SsaTerm::Return { .. } => "Return",
        SsaTerm::Trap => "Trap",
        SsaTerm::RuntimeFail { .. } => "RuntimeFail",
    }
}

impl CompileProfile {
    /// Formats a human-readable summary table of timings, IR density, and artifact sizes.
    #[must_use]
    pub fn format_report(&self) -> String {
        let mut out = String::new();
        let t = &self.timings_us;
        let total = t.total_us.max(1);
        let pct = |v: u64| -> f64 { (v as f64) * 100.0 / (total as f64) };

        let _ = writeln!(out, "=== Compile Profile ({}) ===", self.target.as_str());
        let _ = writeln!(out, "Pass Timings (total {} us):", t.total_us);
        let passes = [
            ("frontend_decode", t.frontend_decode_us),
            ("lower_frontend_core", t.lower_frontend_core_us),
            ("specialize_typeclasses", t.specialize_typeclasses_us),
            ("lower_algebraic_effects", t.lower_algebraic_effects_us),
            ("thunk_transforms", t.thunk_transforms_us),
            ("simplify_core", t.simplify_core_us),
            ("erase_dependent_args", t.erase_dependent_args_us),
            ("prune_unreachable_funcs", t.prune_unreachable_funcs_us),
            (
                "rewrite_non_tail_recursion",
                t.rewrite_non_tail_recursion_us,
            ),
            ("ssa_lower_func", t.ssa_lower_func_us),
            ("if_convert_diamonds", t.if_convert_diamonds_us),
            ("licm_ssa", t.licm_ssa_us),
            ("cse_ssa", t.cse_ssa_us),
            ("infer_vreg_types", t.infer_vreg_types_us),
            ("lower_trampolines", t.lower_trampolines_us),
            ("insert_shared_dups", t.insert_shared_dups_us),
            ("analyze_uniqueness", t.analyze_uniqueness_us),
            ("vectorize_loops_ssa", t.vectorize_loops_ssa_us),
            ("analyze_local_allocs", t.analyze_local_allocs_us),
            ("compact_cfg", t.compact_cfg_us),
            ("ir_dumps", t.ir_dumps_us),
            ("abi_manifest", t.abi_manifest_us),
            ("backend_codegen", t.backend_codegen_us),
        ];
        for (name, us) in passes {
            let _ = writeln!(out, "  {name:<28} {us:>10} us ({:>5.1}%)", pct(us));
        }

        let ir = &self.ir;
        let total_ops = ir.ssa_insts + ir.ssa_terms;
        let op_pct = |v: usize| -> f64 {
            if total_ops == 0 {
                0.0
            } else {
                (v as f64) * 100.0 / (total_ops as f64)
            }
        };
        let _ = writeln!(
            out,
            "IR Summary: core_funcs={}, ssa_funcs={}, ssa_blocks={}, ssa_insts={}, ssa_terms={}, total_ops={}",
            ir.core_funcs, ir.ssa_funcs, ir.ssa_blocks, ir.ssa_insts, ir.ssa_terms, total_ops
        );
        for (label, cat) in [
            ("regular", &ir.regular),
            ("direct_rec", &ir.direct_rec),
            ("cps_tramp", &ir.cps_tramp),
        ] {
            let _ = writeln!(
                out,
                "  {label:<12} funcs={:>4}  insts={:>5}  terms={:>5}  ops={:>5} ({:>5.1}%)",
                cat.funcs,
                cat.insts,
                cat.terms,
                cat.total_ops(),
                op_pct(cat.total_ops())
            );
        }

        let mut top_insts: Vec<(&str, usize)> = ir
            .inst_counts
            .iter()
            .map(|(k, &v)| (k.as_str(), v))
            .collect();
        top_insts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        if !top_insts.is_empty() {
            let formatted: Vec<String> = top_insts
                .iter()
                .take(10)
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            let _ = writeln!(out, "  top_insts: {}", formatted.join(", "));
        }
        if !ir.term_counts.is_empty() {
            let formatted: Vec<String> = ir
                .term_counts
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            let _ = writeln!(out, "  terms: {}", formatted.join(", "));
        }

        let art = &self.artifact;
        let _ = writeln!(
            out,
            "Artifact Size: total={} B, abi_exports={}, abi_ctors={}, abi_custom_section={} B",
            art.total_bytes, art.abi_exports, art.abi_ctors, art.abi_custom_section_bytes
        );
        if !art.wasm_sections.is_empty() {
            let denom = art.total_bytes.max(1);
            let _ = writeln!(
                out,
                "  Wasm Sections (code_funcs={}, code_body_bytes={} B):",
                art.wasm_code_funcs, art.wasm_code_body_bytes
            );
            for sec in &art.wasm_sections {
                let spct = (sec.bytes as f64) * 100.0 / (denom as f64);
                let _ = writeln!(
                    out,
                    "    [{:>2}] {:<24} {:>8} B ({:>5.1}%)",
                    sec.id, sec.name, sec.bytes, spct
                );
            }
            if !art.wasm_top_funcs.is_empty() {
                let top_fmt: Vec<String> = art
                    .wasm_top_funcs
                    .iter()
                    .map(|f| format!("[{}]:{}B", f.index, f.bytes))
                    .collect();
                let _ = writeln!(out, "  Wasm Top Code Funcs: {}", top_fmt.join(", "));
            }
        }
        if let Some(native) = &art.native {
            let _ = writeln!(
                out,
                "  Native Sections: .text={} B, .rodata={} B, .data={} B, symbols={}",
                native.text_bytes, native.rodata_bytes, native.data_bytes, native.total_symbols
            );
            if let Some(m) = native.aarch64_metrics {
                let _ = writeln!(
                    out,
                    "  AArch64 Metrics: total_insns={}, mem_insns={}, branch_insns={}",
                    m.total_insns, m.mem_insns, m.branch_insns
                );
            }
            let text_denom = native.text_bytes.max(1);
            let cats = &native.categories;
            for (label, c) in [
                ("runtime_or_entry", &cats.runtime_or_entry),
                ("thunk", &cats.thunk),
                ("adapter", &cats.adapter),
                ("direct_rec", &cats.direct_rec),
                ("cps_tramp", &cats.cps_tramp),
                ("user", &cats.user),
            ] {
                let cpct = (c.bytes as f64) * 100.0 / (text_denom as f64);
                let _ = writeln!(
                    out,
                    "    {:<18} syms={:>4}  bytes={:>7} B ({:>5.1}%)",
                    label, c.symbols, c.bytes, cpct
                );
            }
        }
        out
    }

    /// Formats the profile as a single-line dependency-free JSON object.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mut out = String::with_capacity(1024);
        out.push('{');
        out.push_str("\"target\":");
        push_json_str(&mut out, self.target.as_str());

        let t = &self.timings_us;
        let _ = write!(
            out,
            ",\"timings_us\":{{\"frontend_decode_us\":{},\"lower_frontend_core_us\":{},\"specialize_typeclasses_us\":{},\"lower_algebraic_effects_us\":{},\"thunk_transforms_us\":{},\"simplify_core_us\":{},\"erase_dependent_args_us\":{},\"prune_unreachable_funcs_us\":{},\"rewrite_non_tail_recursion_us\":{},\"ssa_lower_func_us\":{},\"if_convert_diamonds_us\":{},\"licm_ssa_us\":{},\"cse_ssa_us\":{},\"infer_vreg_types_us\":{},\"lower_trampolines_us\":{},\"insert_shared_dups_us\":{},\"analyze_uniqueness_us\":{},\"vectorize_loops_ssa_us\":{},\"analyze_local_allocs_us\":{},\"compact_cfg_us\":{},\"ir_dumps_us\":{},\"abi_manifest_us\":{},\"backend_codegen_us\":{},\"total_us\":{}}}",
            t.frontend_decode_us,
            t.lower_frontend_core_us,
            t.specialize_typeclasses_us,
            t.lower_algebraic_effects_us,
            t.thunk_transforms_us,
            t.simplify_core_us,
            t.erase_dependent_args_us,
            t.prune_unreachable_funcs_us,
            t.rewrite_non_tail_recursion_us,
            t.ssa_lower_func_us,
            t.if_convert_diamonds_us,
            t.licm_ssa_us,
            t.cse_ssa_us,
            t.infer_vreg_types_us,
            t.lower_trampolines_us,
            t.insert_shared_dups_us,
            t.analyze_uniqueness_us,
            t.vectorize_loops_ssa_us,
            t.analyze_local_allocs_us,
            t.compact_cfg_us,
            t.ir_dumps_us,
            t.abi_manifest_us,
            t.backend_codegen_us,
            t.total_us
        );

        let ir = &self.ir;
        let _ = write!(
            out,
            ",\"ir\":{{\"core_funcs\":{},\"ssa_funcs\":{},\"ssa_blocks\":{},\"ssa_insts\":{},\"ssa_terms\":{},\"categories\":{{\"regular\":{{\"funcs\":{},\"insts\":{},\"terms\":{},\"total_ops\":{}}},\"direct_rec\":{{\"funcs\":{},\"insts\":{},\"terms\":{},\"total_ops\":{}}},\"cps_tramp\":{{\"funcs\":{},\"insts\":{},\"terms\":{},\"total_ops\":{}}}}},\"inst_counts\":",
            ir.core_funcs,
            ir.ssa_funcs,
            ir.ssa_blocks,
            ir.ssa_insts,
            ir.ssa_terms,
            ir.regular.funcs,
            ir.regular.insts,
            ir.regular.terms,
            ir.regular.total_ops(),
            ir.direct_rec.funcs,
            ir.direct_rec.insts,
            ir.direct_rec.terms,
            ir.direct_rec.total_ops(),
            ir.cps_tramp.funcs,
            ir.cps_tramp.insts,
            ir.cps_tramp.terms,
            ir.cps_tramp.total_ops(),
        );
        push_json_count_map(&mut out, &ir.inst_counts);
        out.push_str(",\"term_counts\":");
        push_json_count_map(&mut out, &ir.term_counts);
        out.push('}');

        let art = &self.artifact;
        let _ = write!(
            out,
            ",\"artifact\":{{\"total_bytes\":{},\"abi_custom_section_bytes\":{},\"abi_exports\":{},\"abi_ctors\":{},\"wasm_code_funcs\":{},\"wasm_code_body_bytes\":{},\"wasm_sections\":[",
            art.total_bytes,
            art.abi_custom_section_bytes,
            art.abi_exports,
            art.abi_ctors,
            art.wasm_code_funcs,
            art.wasm_code_body_bytes
        );
        for (i, sec) in art.wasm_sections.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"id\":{},\"name\":", sec.id);
            push_json_str(&mut out, &sec.name);
            let _ = write!(out, ",\"bytes\":{}}}", sec.bytes);
        }
        out.push_str("],\"wasm_top_funcs\":[");
        for (i, f) in art.wasm_top_funcs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"index\":{},\"bytes\":{}}}", f.index, f.bytes);
        }
        out.push_str("],\"native\":");
        match &art.native {
            None => out.push_str("null"),
            Some(nat) => {
                let _ = write!(
                    out,
                    "{{\"text_bytes\":{},\"rodata_bytes\":{},\"data_bytes\":{},\"total_symbols\":{},\"aarch64_metrics\":",
                    nat.text_bytes, nat.rodata_bytes, nat.data_bytes, nat.total_symbols
                );
                match nat.aarch64_metrics {
                    None => out.push_str("null"),
                    Some(m) => {
                        let _ = write!(
                            out,
                            "{{\"total_insns\":{},\"mem_insns\":{},\"branch_insns\":{}}}",
                            m.total_insns, m.mem_insns, m.branch_insns
                        );
                    }
                }
                let c = &nat.categories;
                let _ = write!(
                    out,
                    ",\"categories\":{{\"runtime_or_entry\":{{\"symbols\":{},\"bytes\":{}}},\"thunk\":{{\"symbols\":{},\"bytes\":{}}},\"adapter\":{{\"symbols\":{},\"bytes\":{}}},\"direct_rec\":{{\"symbols\":{},\"bytes\":{}}},\"cps_tramp\":{{\"symbols\":{},\"bytes\":{}}},\"user\":{{\"symbols\":{},\"bytes\":{}}}}}}}",
                    c.runtime_or_entry.symbols,
                    c.runtime_or_entry.bytes,
                    c.thunk.symbols,
                    c.thunk.bytes,
                    c.adapter.symbols,
                    c.adapter.bytes,
                    c.direct_rec.symbols,
                    c.direct_rec.bytes,
                    c.cps_tramp.symbols,
                    c.cps_tramp.bytes,
                    c.user.symbols,
                    c.user.bytes
                );
            }
        }
        out.push_str("}}");
        out
    }
}

fn push_json_count_map(out: &mut String, map: &BTreeMap<String, usize>) {
    out.push('{');
    for (i, (k, v)) in map.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(out, k);
        let _ = write!(out, ":{v}");
    }
    out.push('}');
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_timer_does_not_panic() {
        let timer = ProfileTimer::start();
        let _ = timer.elapsed_us();
    }

    #[test]
    fn json_escapes_control_chars_single_line() {
        let mut prof = CompileProfile::default();
        prof.ir
            .inst_counts
            .insert("Line\nBreak\"Quote".to_owned(), 3);
        let json = prof.to_json_string();
        assert_eq!(json.lines().count(), 1);
        assert!(json.contains("Line\\nBreak\\\"Quote"));
    }
}
