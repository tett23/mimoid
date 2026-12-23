//! `mimoid`: a compiler backend specialized for functional programming languages.

pub use mimoid_ir::builtins;
#[cfg(feature = "c-abi")]
pub mod c_abi;
pub use mimoid_wasm::component;
#[cfg(feature = "emet-frontend")]
pub mod emet;
pub use mimoid_ir::frontend_ir;
#[cfg(feature = "emet-frontend")]
pub mod json;
pub mod mcore {
    #[cfg(feature = "emet-frontend")]
    pub use crate::emet::elaborate_and_optimize;
    pub use mimoid_ir::mcore::*;
}
pub use mimoid_ir::mssa;
pub use mimoid_ir::profiler;
pub use mimoid_ir::runtime;
pub use mimoid_ir::sym;
pub use mimoid_native as native;
pub use mimoid_wasm::wasm;

#[cfg(feature = "emet-frontend")]
pub use emet::ast;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub use builtins::ValType;
pub use frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendHostEffect,
};
pub use mcore::{OptimizationStats, PrimOp, Purity};
pub use mimoid_ir::{
    AbiCtorSig, AbiFuncSig, AbiManifest, CompileOptions, DEFAULT_HOST_IMPORT_MODULE,
    DEFAULT_RUN_STACK_BYTES, EmitKind, HostDispatchMode, MeteringMode, NativeCodeMetrics,
    ResourceLimits, RtHostEffects, TailCallMode, TargetTriple, TrapMode,
};
pub use mssa::ConcurrencyMode;
pub use native::measure_aarch64_text_metrics;
pub use profiler::{
    ArtifactSizeBreakdown, CompileProfile, IrCategoryStats, IrProfileSummary,
    NativeArtifactProfile, NativeSymbolCategories, NativeSymbolCategoryStats, PassTimingUs,
    ProfileTimer, WasmFuncSize, WasmSectionSize, WasmSizeSummary,
};

/// Output artifacts and optimization metrics produced by `mimoid`.
#[derive(Debug, Clone)]
pub struct CompileOutput {
    pub target: TargetTriple,
    pub artifact: Vec<u8>,
    pub wasm: Vec<u8>,
    pub mcore_ir: String,
    pub mssa_ir: String,
    pub stats: OptimizationStats,
    pub abi: AbiManifest,
    pub profile: Option<CompileProfile>,
    /// Runtime origin table passed in by the frontend; `__mimoid_last_error_origin` indexes it (ADR 0161).
    pub origins: Vec<mcore::RuntimeOrigin>,
}

/// Machine-readable category for [`CompileError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompileErrorKind {
    Decode,
    Validation,
    UnhandledEffect,
    Lowering,
    Backend,
    Unsupported,
}

/// Errors produced during AST decoding, lowering, optimization, or backend emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub kind: CompileErrorKind,
    pub message: String,
}

impl CompileError {
    /// Creates a structured compilation error.
    pub fn new(kind: CompileErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn classify_message(kind: CompileErrorKind, msg: String) -> Self {
        let inferred = if msg.contains("unhandled algebraic effect") {
            CompileErrorKind::UnhandledEffect
        } else if msg.contains("BigIntLit")
            || msg.contains("schema_version")
            || msg.contains("host effect")
            || msg.contains("exceeds limit")
        {
            CompileErrorKind::Validation
        } else {
            kind
        };
        Self {
            kind: inferred,
            message: msg,
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CompileError {}

/// Returns the crate version string.
#[must_use]
pub const fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

const DEFAULT_COMPILE_STACK_BYTES: usize = 64 * 1024 * 1024;

fn run_with_compile_stack<T, F>(f: F) -> T
where
    F: FnOnce() -> T + Send,
    T: Send,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut slot = Some(f);
        let scoped = std::thread::scope(|scope| {
            let slot_ref = &mut slot;
            let handle = std::thread::Builder::new()
                .name("mimoid-compile".to_owned())
                .stack_size(DEFAULT_COMPILE_STACK_BYTES)
                .spawn_scoped(scope, move || {
                    let f = slot_ref.take().expect("compile closure must run once");
                    f()
                });
            match handle {
                Ok(h) => Some(h.join()),
                Err(_) => None,
            }
        });
        match scoped {
            Some(Ok(val)) => val,
            Some(Err(payload)) => std::panic::resume_unwind(payload),
            None => slot.take().expect("compile closure must run once")(),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        f()
    }
}

/// Compiles a language-neutral `mcore-ir v1` binary (`MCOR`) document into the selected target artifact.
pub fn compile_mcore_binary(
    bytes: &[u8],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    run_with_compile_stack(|| {
        let mut prof_ctx = opts
            .enable_profiling
            .then(|| (ProfileTimer::start(), PassTimingUs::default()));
        let module = profiler::measure_slot_us(
            prof_ctx.as_mut().map(|(_, t)| &mut t.frontend_decode_us),
            || frontend_ir::parse_frontend_core_binary(bytes),
        )
        .map_err(|msg| CompileError::classify_message(CompileErrorKind::Decode, msg))?;
        compile_frontend_core_with_profile(&module, opts, prof_ctx)
    })
}

/// Compiles a single `FrontendCoreModule` (`mcore-ir v1` or `v2`) into the selected target artifact.
pub fn compile_frontend_core(
    module: &frontend_ir::FrontendCoreModule,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    run_with_compile_stack(|| {
        let prof_ctx = opts
            .enable_profiling
            .then(|| (ProfileTimer::start(), PassTimingUs::default()));
        compile_frontend_core_with_profile(module, opts, prof_ctx)
    })
}

fn compile_frontend_core_with_profile(
    module: &frontend_ir::FrontendCoreModule,
    opts: &CompileOptions,
    mut prof_ctx: Option<(ProfileTimer, PassTimingUs)>,
) -> Result<CompileOutput, CompileError> {
    let program = profiler::measure_slot_us(
        prof_ctx
            .as_mut()
            .map(|(_, t)| &mut t.lower_frontend_core_us),
        || frontend_ir::lower_frontend_core(module),
    )
    .map_err(|e| CompileError::classify_message(CompileErrorKind::Validation, e.to_string()))?;
    compile_core_program_with_profile(program, opts, prof_ctx)
}

/// Links multiple validated `FrontendCoreModule`s (`mcore-ir v1`/`v2`) into a single merged module.
///
/// Identical duplicate entries (such as shared constructors or prelude helpers) are deduplicated,
/// while differing definitions sharing the same name return [`CompileErrorKind::Validation`].
pub fn link_frontend_modules(
    modules: &[frontend_ir::FrontendCoreModule],
) -> Result<frontend_ir::FrontendCoreModule, CompileError> {
    if modules.is_empty() {
        return Err(CompileError::new(
            CompileErrorKind::Validation,
            "expected at least one module to link",
        ));
    }

    let mut schema_version = frontend_ir::MCORE_IR_SCHEMA_VERSION;
    let mut langs = BTreeSet::new();
    let mut ctors: Vec<FrontendCtor> = Vec::new();
    let mut ctor_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut builtins: Vec<FrontendBuiltin> = Vec::new();
    let mut builtin_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut host_effects: Vec<FrontendHostEffect> = Vec::new();
    let mut host_idx: BTreeMap<(Option<String>, String), usize> = BTreeMap::new();
    let mut funcs: Vec<FrontendFunc> = Vec::new();
    let mut func_idx: BTreeMap<String, usize> = BTreeMap::new();
    // Origins are merged by message so identical prelude functions stay identical (ADR 0161).
    let mut origins: Vec<frontend_ir::RuntimeOrigin> = Vec::new();
    let mut origin_idx: BTreeMap<String, u32> = BTreeMap::new();
    let mut cafs: Vec<frontend_ir::CafDecl> = Vec::new();
    let mut caf_idx: BTreeMap<String, usize> = BTreeMap::new();

    for m in modules {
        let remap: Vec<frontend_ir::OriginId> = m
            .origins
            .iter()
            .map(|o| {
                let next = origins.len() as u32;
                let id = *origin_idx
                    .entry(o.cyclic_message.clone())
                    .or_insert_with(|| {
                        origins.push(o.clone());
                        next
                    });
                frontend_ir::OriginId(id)
            })
            .collect();
        let remap_origin = |o: frontend_ir::OriginId| remap.get(o.0 as usize).copied().unwrap_or(o);
        m.validate_structural()
            .map_err(|msg| CompileError::classify_message(CompileErrorKind::Validation, msg))?;
        if m.schema_version == frontend_ir::MCORE_IR_SCHEMA_VERSION_V2 {
            schema_version = frontend_ir::MCORE_IR_SCHEMA_VERSION_V2;
        }
        if let Some(lang) = &m.source_lang {
            langs.insert(lang.clone());
        }
        for c in &m.ctors {
            if let Some(&idx) = ctor_idx.get(&c.name) {
                if &ctors[idx] != c {
                    return Err(CompileError::new(
                        CompileErrorKind::Validation,
                        format!(
                            "conflicting constructor definition '{}' during module link",
                            c.name
                        ),
                    ));
                }
            } else {
                ctor_idx.insert(c.name.clone(), ctors.len());
                ctors.push(c.clone());
            }
        }
        for b in &m.builtins {
            if let Some(&idx) = builtin_idx.get(&b.name) {
                if &builtins[idx] != b {
                    return Err(CompileError::new(
                        CompileErrorKind::Validation,
                        format!(
                            "conflicting builtin definition '{}' during module link",
                            b.name
                        ),
                    ));
                }
            } else {
                builtin_idx.insert(b.name.clone(), builtins.len());
                builtins.push(b.clone());
            }
        }
        for he in &m.host_effects {
            let key = (he.eff.clone(), he.op.clone());
            if let Some(&idx) = host_idx.get(&key) {
                if &host_effects[idx] != he {
                    return Err(CompileError::new(
                        CompileErrorKind::Validation,
                        format!("conflicting host effect '{}' during module link", he.op),
                    ));
                }
            } else {
                host_idx.insert(key, host_effects.len());
                host_effects.push(he.clone());
            }
        }
        for c in &m.cafs {
            let c = frontend_ir::CafDecl {
                func: c.func.clone(),
                origin: c.origin.map(remap_origin),
            };
            if let Some(&idx) = caf_idx.get(&c.func) {
                if cafs[idx] != c {
                    return Err(CompileError::new(
                        CompileErrorKind::Validation,
                        format!(
                            "conflicting CAF declaration '{}' during module link",
                            c.func
                        ),
                    ));
                }
            } else {
                caf_idx.insert(c.func.clone(), cafs.len());
                cafs.push(c);
            }
        }
        for f in &m.funcs {
            let mut remapped;
            let f = if m.origins.is_empty() {
                f
            } else {
                remapped = f.clone();
                frontend_ir::for_each_cycle_mode_mut(&mut remapped.body, &mut |mode| {
                    if let frontend_ir::CycleMode::BlackholeAt(o) = mode {
                        *o = remap_origin(*o);
                    }
                });
                &remapped
            };
            if let Some(&idx) = func_idx.get(&f.name) {
                if &funcs[idx] != f {
                    return Err(CompileError::new(
                        CompileErrorKind::Validation,
                        format!(
                            "conflicting function definition '{}' during module link",
                            f.name
                        ),
                    ));
                }
            } else {
                func_idx.insert(f.name.clone(), funcs.len());
                funcs.push(f.clone());
            }
        }
    }

    let source_lang = if langs.len() == 1 {
        langs.into_iter().next()
    } else {
        None
    };

    Ok(frontend_ir::FrontendCoreModule {
        origins,
        cafs,
        schema_version,
        source_lang,
        ctors,
        builtins,
        host_effects,
        funcs,
    })
}

/// Decodes and links multiple `MCOR` binary modules into one combined `MCOR` binary stream.
pub fn link_mcore_binaries(inputs: &[&[u8]]) -> Result<Vec<u8>, CompileError> {
    if inputs.is_empty() {
        return Err(CompileError::new(
            CompileErrorKind::Validation,
            "expected at least one MCOR binary input to link",
        ));
    }
    let mut modules = Vec::with_capacity(inputs.len());
    for bytes in inputs {
        let m = frontend_ir::parse_frontend_core_binary(bytes)
            .map_err(|msg| CompileError::classify_message(CompileErrorKind::Decode, msg))?;
        modules.push(m);
    }
    let merged = link_frontend_modules(&modules)?;
    Ok(merged.to_binary_bytes())
}

/// Links and compiles multiple `MCOR` binary modules into the selected target artifact.
pub fn compile_mcore_binaries(
    inputs: &[&[u8]],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    if inputs.is_empty() {
        return Err(CompileError::new(
            CompileErrorKind::Validation,
            "expected at least one MCOR binary input to compile",
        ));
    }
    let mut prof_ctx = opts
        .enable_profiling
        .then(|| (ProfileTimer::start(), PassTimingUs::default()));
    let modules = profiler::measure_slot_us(
        prof_ctx.as_mut().map(|(_, t)| &mut t.frontend_decode_us),
        || {
            let mut modules = Vec::with_capacity(inputs.len());
            for bytes in inputs {
                let m = frontend_ir::parse_frontend_core_binary(bytes)
                    .map_err(|msg| CompileError::classify_message(CompileErrorKind::Decode, msg))?;
                modules.push(m);
            }
            Ok::<_, CompileError>(modules)
        },
    )?;
    compile_frontend_cores_with_profile(&modules, opts, prof_ctx)
}

/// Compiles one or more `FrontendCoreModule`s (`mcore-ir v1` or `v2`) into the selected target artifact.
pub fn compile_frontend_cores(
    modules: &[frontend_ir::FrontendCoreModule],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let prof_ctx = opts
        .enable_profiling
        .then(|| (ProfileTimer::start(), PassTimingUs::default()));
    compile_frontend_cores_with_profile(modules, opts, prof_ctx)
}

fn compile_frontend_cores_with_profile(
    modules: &[frontend_ir::FrontendCoreModule],
    opts: &CompileOptions,
    mut prof_ctx: Option<(ProfileTimer, PassTimingUs)>,
) -> Result<CompileOutput, CompileError> {
    let linked = profiler::measure_slot_us(
        prof_ctx
            .as_mut()
            .map(|(_, t)| &mut t.lower_frontend_core_us),
        || link_frontend_modules(modules),
    )?;
    compile_frontend_core_with_profile(&linked, opts, prof_ctx)
}

#[doc(hidden)]
pub fn prepare_codegen_ir(
    ssa: &mut mssa::SsaProgram,
    opts: &CompileOptions,
    mut timings: Option<&mut PassTimingUs>,
) -> (AbiManifest, Option<wasm::WasmHostImportCollection>) {
    let abi = profiler::measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.abi_manifest_us),
        || AbiManifest::from_ssa(ssa),
    );
    if !opts.optimize || opts.limits.metering != MeteringMode::Disabled {
        return (abi, None);
    }

    // Preserve imports and opaque type IDs in their original order before removing blocks.
    let import_module = match opts.target {
        TargetTriple::Wasm32UnknownUnknown | TargetTriple::Wasm32Wasip1 => {
            Some(opts.host_import_module.as_str())
        }
        TargetTriple::Wasm32Wasip2 => Some(DEFAULT_HOST_IMPORT_MODULE),
        _ => None,
    };
    let wasm_imports = import_module.map(|module| {
        profiler::measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.backend_codegen_us),
            || wasm::collect_wasm_host_imports(ssa, module),
        )
    });
    profiler::measure_slot_us(timings.map(|t| &mut t.compact_cfg_us), || {
        mssa::compact_cfg(ssa);
    });
    (abi, wasm_imports)
}

/// How the loops of `target` are vectorized (ADR 0171).
const fn simd_options(target: TargetTriple, metered: bool) -> mssa::SimdOptions {
    use mssa::{SimdWidth, Split, Unroll};
    // Every target is named, so that a new one cannot fall back to the settings of another.
    let (width, unroll, split, min_cheap) = match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => (SimdWidth::W128, Unroll::Arithmetic, Split::Arrays, 8),
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu => {
            (SimdWidth::W128, Unroll::Always, Split::Integers, 8)
        }
        TargetTriple::X86_64UnknownLinuxGnu
        | TargetTriple::X86_64UnknownLinuxMusl
        | TargetTriple::X86_64PcWindowsGnu
        | TargetTriple::X86_64PcWindowsMsvc => {
            (SimdWidth::W256, Unroll::Always, Split::Integers, 24)
        }
    };
    mssa::SimdOptions {
        width,
        // Fuel is charged per block for a single vector.
        unroll: if metered { Unroll::Never } else { unroll },
        in_front: !metered,
        split: if metered { Split::Never } else { split },
        min_cheap,
    }
}

fn compile_core_program_with_profile(
    program: mcore::CoreProgram,
    opts: &CompileOptions,
    mut prof_ctx: Option<(ProfileTimer, PassTimingUs)>,
) -> Result<CompileOutput, CompileError> {
    if opts.target == TargetTriple::Wasm32Wasip2 && opts.emit.is_library() {
        return Err(CompileError::new(
            CompileErrorKind::Unsupported,
            "wasm32-wasip2 does not support StaticLib/SharedLib emit modes",
        ));
    }
    opts.check_run_stack_bytes()
        .map_err(|msg| CompileError::new(CompileErrorKind::Validation, msg))?;
    let effective_opt = opts.optimize && opts.limits.metering != MeteringMode::Exact;
    let (core, mut stats) = mcore::optimize_core_program_profiled(
        program,
        effective_opt,
        prof_ctx.as_mut().map(|(_, t)| t),
    );
    let mcore_ir = if opts.emit_ir_dumps {
        profiler::measure_slot_us(prof_ctx.as_mut().map(|(_, t)| &mut t.ir_dumps_us), || {
            core.to_string()
        })
    } else {
        String::new()
    };
    let simd = (effective_opt && opts.enable_simd)
        .then(|| simd_options(opts.target, opts.limits.metering != MeteringMode::Disabled));
    let mut ssa = mssa::lower_to_ssa_with_options(
        &core,
        effective_opt,
        &mut stats,
        prof_ctx.as_mut().map(|(_, t)| t),
        mssa::LowerToSsaOptions {
            worklist_dce: opts.limits.metering == MeteringMode::Disabled,
            simd,
            count_cycles: opts.reclaims_cycles(),
            continues_after_failure: opts.continues_after_failure(),
        },
    )
    .map_err(|e| CompileError::classify_message(CompileErrorKind::Lowering, e.to_string()))?;
    let metering_active = opts.limits.metering != MeteringMode::Disabled;
    profiler::measure_slot_us(
        prof_ctx.as_mut().map(|(_, t)| &mut t.lower_trampolines_us),
        || {
            mssa::lower_trampolines(
                &mut ssa,
                opts.target,
                opts.tail_call_mode,
                metering_active,
                &mut stats,
            )
        },
    );
    if effective_opt {
        profiler::measure_slot_us(
            prof_ctx
                .as_mut()
                .map(|(_, t)| &mut t.analyze_local_allocs_us),
            || mssa::analyze_local_allocs(&mut ssa, &mut stats),
        );
    }
    let (abi, wasm_imports) = prepare_codegen_ir(
        &mut ssa,
        opts,
        prof_ctx.as_mut().map(|(_, timings)| timings),
    );
    let mssa_ir = if opts.emit_ir_dumps {
        profiler::measure_slot_us(prof_ctx.as_mut().map(|(_, t)| &mut t.ir_dumps_us), || {
            ssa.to_string()
        })
    } else {
        String::new()
    };
    let profiling_enabled = prof_ctx.is_some();
    let (artifact, native_profile) = profiler::measure_slot_us(
        prof_ctx.as_mut().map(|(_, t)| &mut t.backend_codegen_us),
        || match opts.target {
            TargetTriple::Wasm32UnknownUnknown | TargetTriple::Wasm32Wasip1 => {
                wasm::emit_wasm_with_imports(&ssa, opts, &abi, wasm_imports).map(|b| (b, None))
            }
            TargetTriple::Wasm32Wasip2 => {
                component::emit_component_with_imports(&ssa, opts.tail_call_mode, wasm_imports)
                    .map(|b| (b, None))
            }
            TargetTriple::Aarch64AppleDarwin
            | TargetTriple::Aarch64UnknownLinuxGnu
            | TargetTriple::X86_64UnknownLinuxGnu
            | TargetTriple::X86_64UnknownLinuxMusl
            | TargetTriple::X86_64PcWindowsGnu
            | TargetTriple::X86_64PcWindowsMsvc => {
                native::emit_native_with_options_profiled(&ssa, opts, &abi, profiling_enabled)
            }
        },
    )
    .map_err(|e| CompileError::classify_message(CompileErrorKind::Backend, e.to_string()))?;
    let wasm = match opts.target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => artifact.clone(),
        _ => Vec::new(),
    };
    let profile = prof_ctx.map(|(total_timer, mut timings_us)| {
        let ir = profiler::summarize_ir(&core, &ssa);
        let wasm_summary = if !wasm.is_empty() {
            Some(wasm::inspect_wasm_sizes(&wasm))
        } else {
            None
        };
        let (
            wasm_sections,
            wasm_code_funcs,
            wasm_code_body_bytes,
            wasm_top_funcs,
            abi_custom_section_bytes,
        ) = match wasm_summary {
            Some(w) => (
                w.sections,
                w.code_funcs,
                w.code_body_bytes,
                w.top_funcs,
                w.abi_custom_section_bytes,
            ),
            None => (Vec::new(), 0, 0, Vec::new(), 0),
        };
        timings_us.total_us = total_timer.elapsed_us();
        CompileProfile {
            target: opts.target,
            timings_us,
            ir,
            artifact: ArtifactSizeBreakdown {
                total_bytes: artifact.len(),
                wasm_sections,
                wasm_code_funcs,
                wasm_code_body_bytes,
                wasm_top_funcs,
                abi_custom_section_bytes,
                abi_exports: abi.exports.len(),
                abi_ctors: abi.ctors.len(),
                native: native_profile,
            },
        }
    });
    Ok(CompileOutput {
        target: opts.target,
        artifact,
        wasm,
        mcore_ir,
        mssa_ir,
        stats,
        abi,
        profile,
        origins: core.origins.clone(),
    })
}

/// Compiles an Emet AST JSON (produced by `peg-hs` over `grammar/Emet.hpeg`) into a WebAssembly module.
#[cfg(feature = "emet-frontend")]
pub fn compile_ast_json(json: &str, opts: &CompileOptions) -> Result<CompileOutput, CompileError> {
    compile_ast(opts, || ast::parse_module_json(json))
}

/// Compiles a single Emet AST read incrementally from a CBOR input stream.
#[cfg(feature = "emet-frontend")]
pub fn compile_ast_cbor(
    input: impl std::io::BufRead,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    compile_ast(opts, || ast::parse_module_cbor(input))
}

#[cfg(feature = "emet-frontend")]
fn compile_ast(
    opts: &CompileOptions,
    decode: impl FnOnce() -> Result<ast::Module, ast::AstError>,
) -> Result<CompileOutput, CompileError> {
    let mut prof_ctx = opts
        .enable_profiling
        .then(|| (ProfileTimer::start(), PassTimingUs::default()));
    let module = profiler::measure_slot_us(
        prof_ctx.as_mut().map(|(_, t)| &mut t.frontend_decode_us),
        decode,
    )
    .map_err(|e| CompileError::new(CompileErrorKind::Decode, e.to_string()))?;
    compile_modules_with_profile(&[module], opts, prof_ctx)
}

/// Compiles one or more pre-parsed Emet AST modules (imported modules followed by the entry module).
#[cfg(feature = "emet-frontend")]
pub fn compile_modules(
    modules: &[ast::Module],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let prof_ctx = opts
        .enable_profiling
        .then(|| (ProfileTimer::start(), PassTimingUs::default()));
    compile_modules_with_profile(modules, opts, prof_ctx)
}

#[cfg(feature = "emet-frontend")]
fn compile_modules_with_profile(
    modules: &[ast::Module],
    opts: &CompileOptions,
    mut prof_ctx: Option<(ProfileTimer, PassTimingUs)>,
) -> Result<CompileOutput, CompileError> {
    let fc = profiler::measure_slot_us(
        prof_ctx
            .as_mut()
            .map(|(_, t)| &mut t.lower_frontend_core_us),
        || emet::lower_modules_to_frontend_core(modules),
    )
    .map_err(|e| CompileError::new(CompileErrorKind::Lowering, e.to_string()))?;
    compile_frontend_core_with_profile(&fc, opts, prof_ctx)
}

#[cfg(test)]
mod tests {
    use super::{run_with_compile_stack, version};

    #[test]
    fn version_is_non_empty() {
        assert!(!version().is_empty());
    }

    #[test]
    fn adr0155_i5_compile_stack_panic_propagates() {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let name = run_with_compile_stack(|| std::thread::current().name().map(str::to_owned));
            assert_eq!(name.as_deref(), Some("mimoid-compile"));
        }

        let res = std::panic::catch_unwind(|| {
            run_with_compile_stack(|| {
                panic!("adr0155-expected-panic");
            });
        });
        let err = res.expect_err("panic inside run_with_compile_stack must propagate");
        let msg = err
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| err.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("");
        assert!(
            msg.contains("adr0155-expected-panic"),
            "unexpected panic payload: {msg}"
        );
    }
}
