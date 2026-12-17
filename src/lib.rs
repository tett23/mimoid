//! `mimoid`: a compiler backend specialized for functional programming languages.

pub mod builtins;
#[cfg(feature = "c-abi")]
pub mod c_abi;
pub mod component;
#[cfg(feature = "emet-frontend")]
pub mod emet;
pub mod frontend_ir;
#[cfg(feature = "emet-frontend")]
pub mod json;
pub mod mcore;
pub mod mssa;
pub mod native;
pub mod profiler;
pub mod runtime;
pub mod sym;
pub mod wasm;
pub(crate) mod wasm_embed;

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
pub use mssa::ConcurrencyMode;
pub use native::{NativeCodeMetrics, measure_aarch64_text_metrics};
pub use profiler::{
    ArtifactSizeBreakdown, CompileProfile, IrCategoryStats, IrProfileSummary,
    NativeArtifactProfile, NativeSymbolCategories, NativeSymbolCategoryStats, PassTimingUs,
    ProfileTimer, WasmFuncSize, WasmSectionSize, WasmSizeSummary,
};
pub use wasm::TailCallMode;

/// Tier-1 compilation targets supported by `mimoid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetTriple {
    #[default]
    Wasm32UnknownUnknown,
    Wasm32Wasip1,
    Wasm32Wasip2,
    Aarch64AppleDarwin,
    Aarch64UnknownLinuxGnu,
    X86_64UnknownLinuxGnu,
    X86_64UnknownLinuxMusl,
}

impl TargetTriple {
    /// All seven Tier-1 targets in canonical order.
    #[must_use]
    pub const fn all() -> [Self; 7] {
        [
            Self::Wasm32UnknownUnknown,
            Self::Wasm32Wasip1,
            Self::Wasm32Wasip2,
            Self::Aarch64AppleDarwin,
            Self::Aarch64UnknownLinuxGnu,
            Self::X86_64UnknownLinuxGnu,
            Self::X86_64UnknownLinuxMusl,
        ]
    }

    /// Parses a canonical target triple string.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "wasm32-unknown-unknown" => Ok(Self::Wasm32UnknownUnknown),
            "wasm32-wasip1" => Ok(Self::Wasm32Wasip1),
            "wasm32-wasip2" => Ok(Self::Wasm32Wasip2),
            "aarch64-apple-darwin" => Ok(Self::Aarch64AppleDarwin),
            "aarch64-unknown-linux-gnu" => Ok(Self::Aarch64UnknownLinuxGnu),
            "x86_64-unknown-linux-gnu" => Ok(Self::X86_64UnknownLinuxGnu),
            "x86_64-unknown-linux-musl" => Ok(Self::X86_64UnknownLinuxMusl),
            _ => Err(format!("unsupported target triple '{s}'")),
        }
    }

    /// Returns the canonical triple string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wasm32UnknownUnknown => "wasm32-unknown-unknown",
            Self::Wasm32Wasip1 => "wasm32-wasip1",
            Self::Wasm32Wasip2 => "wasm32-wasip2",
            Self::Aarch64AppleDarwin => "aarch64-apple-darwin",
            Self::Aarch64UnknownLinuxGnu => "aarch64-unknown-linux-gnu",
            Self::X86_64UnknownLinuxGnu => "x86_64-unknown-linux-gnu",
            Self::X86_64UnknownLinuxMusl => "x86_64-unknown-linux-musl",
        }
    }

    /// Returns `true` if this target compiles to native machine code (AArch64 or x86_64).
    #[must_use]
    pub const fn is_native(self) -> bool {
        matches!(
            self,
            Self::Aarch64AppleDarwin
                | Self::Aarch64UnknownLinuxGnu
                | Self::X86_64UnknownLinuxGnu
                | Self::X86_64UnknownLinuxMusl
        )
    }

    /// Returns the default file extension for this target's primary output.
    #[must_use]
    pub const fn default_extension(self) -> &'static str {
        match self {
            Self::Wasm32UnknownUnknown | Self::Wasm32Wasip1 | Self::Wasm32Wasip2 => "wasm",
            Self::Aarch64AppleDarwin
            | Self::Aarch64UnknownLinuxGnu
            | Self::X86_64UnknownLinuxGnu
            | Self::X86_64UnknownLinuxMusl => "o",
        }
    }
}

/// Artifact output format for native and Wasm targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmitKind {
    /// Standalone runnable binary (`Exe`) for native targets, `.wasm` module/component for Wasm targets.
    #[default]
    Auto,
    /// Standalone executable binary (`ET_EXEC` / ad-hoc signed `MH_EXECUTE`) for native targets, or runnable Wasm.
    Exe,
    /// Linkable relocatable object file (`.o`: ELF64 `ET_REL` or Mach-O `MH_OBJECT`).
    Obj,
    /// Embeddable static archive (`.a` for native) or `_start`-less library `.wasm` module.
    StaticLib,
    /// Embeddable dynamic library (`.dylib` / `.so` for native) or `_start`-less library `.wasm` module.
    SharedLib,
}

impl EmitKind {
    /// Parses `--emit` flag values (`auto`, `exe`, `obj`, `staticlib`, `sharedlib`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "exe" => Ok(Self::Exe),
            "obj" => Ok(Self::Obj),
            "staticlib" | "static-lib" | "static_lib" => Ok(Self::StaticLib),
            "sharedlib" | "shared-lib" | "shared_lib" => Ok(Self::SharedLib),
            _ => Err(format!(
                "unsupported emit kind '{s}' (expected auto|exe|obj|staticlib|sharedlib)"
            )),
        }
    }

    /// Returns `true` when producing an embeddable library output.
    #[must_use]
    pub const fn is_library(self) -> bool {
        matches!(self, Self::StaticLib | Self::SharedLib)
    }
}

/// Deterministic runtime fuel and step metering strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MeteringMode {
    /// No runtime fuel or depth instrumentation emitted (zero overhead).
    #[default]
    Disabled,
    /// Weighted step accounting on function prologues, loops, trampolines, and allocations.
    Aggregated,
    /// Exact step accounting with cross-step fusion disabled.
    Exact,
}

/// Runtime trap or structured error unwinding behavior when resource limits are reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrapMode {
    /// Record status code into exported error global and execute hardware/Wasm trap (`unreachable`).
    #[default]
    WasmTrap,
    /// Record status code in execution context and return cleanly without raising OS signals.
    StructuredError,
}

/// Native host effect callback resolution mechanism.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostDispatchMode {
    /// Dispatch through an execution-context callback table pointer (safe across `dlopen` and FFI).
    #[default]
    ContextTable,
    /// Emit direct unresolved C extern references (`__mimoid_host_<op>`) for static linking.
    DirectExtern,
}

/// Runtime resource bounds enforced when metering is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLimits {
    pub metering: MeteringMode,
    pub default_step_limit: i64,
    pub default_depth_limit: u32,
    pub heap_limit_bytes: Option<u64>,
    pub trap_mode: TrapMode,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            metering: MeteringMode::Disabled,
            default_step_limit: 100_000_000,
            default_depth_limit: 10_000,
            heap_limit_bytes: None,
            trap_mode: TrapMode::WasmTrap,
        }
    }
}

const DEFAULT_HOST_IMPORT_MODULE: &str = "golem_host";

/// Compilation options for `mimoid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileOptions {
    pub tail_call_mode: TailCallMode,
    pub optimize: bool,
    pub target: TargetTriple,
    pub emit: EmitKind,
    pub limits: ResourceLimits,
    pub host_import_module: String,
    pub host_dispatch: HostDispatchMode,
    pub symbol_prefix: Option<String>,
    pub emit_ir_dumps: bool,
    pub enable_profiling: bool,
    pub link_options: crate::native::linker::NativeLinkOptions,
    pub enable_simd: bool,
    pub concurrency: ConcurrencyMode,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            tail_call_mode: TailCallMode::ReturnCall,
            optimize: true,
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::Auto,
            limits: ResourceLimits::default(),
            host_import_module: DEFAULT_HOST_IMPORT_MODULE.to_owned(),
            host_dispatch: HostDispatchMode::ContextTable,
            symbol_prefix: None,
            emit_ir_dumps: true,
            enable_profiling: false,
            link_options: crate::native::linker::NativeLinkOptions::default(),
            enable_simd: true,
            concurrency: ConcurrencyMode::SingleThread,
        }
    }
}

impl CompileOptions {
    /// Returns defaults tuned for low-overhead library embedding without IR dump formatting.
    #[must_use]
    pub fn for_embedding() -> Self {
        Self {
            emit_ir_dumps: false,
            ..Self::default()
        }
    }
}

/// Exported function signature recorded in [`AbiManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiFuncSig {
    pub name: String,
    pub params: Vec<ValType>,
    pub ret: ValType,
}

/// Constructor layout signature recorded in [`AbiManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiCtorSig {
    pub name: String,
    pub tag: u32,
    pub arity: usize,
    pub field_types: Vec<ValType>,
}

/// Machine-readable ABI descriptor returned with compiled artifacts and embedded in `"mimoid.abi.v1"`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AbiManifest {
    pub exports: Vec<AbiFuncSig>,
    pub ctors: Vec<AbiCtorSig>,
    pub host_effects: Vec<FrontendHostEffect>,
    pub host_opaque_types: Vec<String>,
}

impl AbiManifest {
    fn from_ssa(ssa: &mssa::SsaProgram) -> Self {
        let exports = ssa
            .funcs
            .iter()
            .filter(|f| f.is_pub || f.name == "main")
            .map(|f| AbiFuncSig {
                name: f.name.clone(),
                params: f
                    .params
                    .iter()
                    .map(|r| f.vreg_types.get(*r).copied().unwrap_or(ValType::Unknown))
                    .collect(),
                ret: f.ret_type,
            })
            .collect();
        let ctors = ssa
            .ctors
            .iter()
            .filter(|(name, _)| {
                !mcore::is_internal_ctor_name(name)
                    && ssa
                        .reachable_ctors
                        .as_ref()
                        .is_none_or(|set| set.contains(name.as_str()))
            })
            .map(|(name, info)| AbiCtorSig {
                name: name.clone(),
                tag: info.tag,
                arity: info.arity,
                field_types: info.field_types.clone(),
            })
            .collect();
        let host_effects = ssa
            .host_effects
            .iter()
            .map(|h| FrontendHostEffect {
                eff: h.eff.clone(),
                op: h.op.clone(),
                params: h.params.clone(),
                ret: h.ret,
                purity: h.purity,
                import_module: h.import_module.clone(),
                import_name: h.import_name.clone(),
                metered: h.metered,
            })
            .collect();
        let mut opaque_set = BTreeSet::new();
        for f in &ssa.funcs {
            for bb in &f.blocks {
                for inst in &bb.insts {
                    if let mssa::SsaInst::HostOpaqueLit { type_tag, .. } = inst {
                        opaque_set.insert(type_tag.clone());
                    }
                }
            }
        }
        Self {
            exports,
            ctors,
            host_effects,
            host_opaque_types: opaque_set.into_iter().collect(),
        }
    }

    /// Encodes this manifest into the canonical `"mimoid.abi.v1"` binary payload.
    #[must_use]
    pub fn to_custom_section_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MABI");
        out.extend_from_slice(&1u16.to_le_bytes());

        abi_write_uleb(self.exports.len() as u64, &mut out);
        for f in &self.exports {
            abi_write_str(&f.name, &mut out);
            abi_write_uleb(f.params.len() as u64, &mut out);
            for vt in &f.params {
                out.push(abi_val_tag(*vt));
            }
            out.push(abi_val_tag(f.ret));
        }

        abi_write_uleb(self.ctors.len() as u64, &mut out);
        for c in &self.ctors {
            abi_write_str(&c.name, &mut out);
            abi_write_uleb(u64::from(c.tag), &mut out);
            abi_write_uleb(c.arity as u64, &mut out);
            abi_write_uleb(c.field_types.len() as u64, &mut out);
            for vt in &c.field_types {
                out.push(abi_val_tag(*vt));
            }
        }

        abi_write_uleb(self.host_effects.len() as u64, &mut out);
        for he in &self.host_effects {
            abi_write_opt_str(he.eff.as_deref(), &mut out);
            abi_write_str(&he.op, &mut out);
            abi_write_uleb(he.params.len() as u64, &mut out);
            for vt in &he.params {
                out.push(abi_val_tag(*vt));
            }
            out.push(abi_val_tag(he.ret));
            out.push(match he.purity {
                Purity::TotalPure => 0,
                Purity::PartialPure => 1,
                Purity::ReadOnlyEffect => 2,
                Purity::MutOrHostEffect => 3,
            });
            abi_write_opt_str(he.import_module.as_deref(), &mut out);
            abi_write_opt_str(he.import_name.as_deref(), &mut out);
            out.push(u8::from(he.metered));
        }

        abi_write_uleb(self.host_opaque_types.len() as u64, &mut out);
        for ty in &self.host_opaque_types {
            abi_write_str(ty, &mut out);
        }
        out
    }

    /// Decodes a `"mimoid.abi.v1"` custom-section payload.
    pub fn from_custom_section_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 6 || &bytes[0..4] != b"MABI" {
            return Err("invalid mimoid.abi.v1 header".to_owned());
        }
        let ver = u16::from_le_bytes([bytes[4], bytes[5]]);
        if ver != 1 {
            return Err(format!("unsupported mimoid.abi version {ver}"));
        }
        let mut pos = 6usize;
        let exp_len = abi_read_uleb(bytes, &mut pos)? as usize;
        let mut exports = Vec::with_capacity(exp_len);
        for _ in 0..exp_len {
            let name = abi_read_str(bytes, &mut pos)?;
            let plen = abi_read_uleb(bytes, &mut pos)? as usize;
            let mut params = Vec::with_capacity(plen);
            for _ in 0..plen {
                params.push(abi_decode_val(abi_read_u8(bytes, &mut pos)?)?);
            }
            let ret = abi_decode_val(abi_read_u8(bytes, &mut pos)?)?;
            exports.push(AbiFuncSig { name, params, ret });
        }

        let ctor_len = abi_read_uleb(bytes, &mut pos)? as usize;
        let mut ctors = Vec::with_capacity(ctor_len);
        for _ in 0..ctor_len {
            let name = abi_read_str(bytes, &mut pos)?;
            let tag = u32::try_from(abi_read_uleb(bytes, &mut pos)?)
                .map_err(|_| "abi ctor tag overflow".to_owned())?;
            let arity = abi_read_uleb(bytes, &mut pos)? as usize;
            let flen = abi_read_uleb(bytes, &mut pos)? as usize;
            let mut field_types = Vec::with_capacity(flen);
            for _ in 0..flen {
                field_types.push(abi_decode_val(abi_read_u8(bytes, &mut pos)?)?);
            }
            ctors.push(AbiCtorSig {
                name,
                tag,
                arity,
                field_types,
            });
        }

        let he_len = abi_read_uleb(bytes, &mut pos)? as usize;
        let mut host_effects = Vec::with_capacity(he_len);
        for _ in 0..he_len {
            let eff = abi_read_opt_str(bytes, &mut pos)?;
            let op = abi_read_str(bytes, &mut pos)?;
            let plen = abi_read_uleb(bytes, &mut pos)? as usize;
            let mut params = Vec::with_capacity(plen);
            for _ in 0..plen {
                params.push(abi_decode_val(abi_read_u8(bytes, &mut pos)?)?);
            }
            let ret = abi_decode_val(abi_read_u8(bytes, &mut pos)?)?;
            let purity = match abi_read_u8(bytes, &mut pos)? {
                0 => Purity::TotalPure,
                1 => Purity::PartialPure,
                2 => Purity::ReadOnlyEffect,
                3 => Purity::MutOrHostEffect,
                other => return Err(format!("invalid abi purity tag {other}")),
            };
            let import_module = abi_read_opt_str(bytes, &mut pos)?;
            let import_name = abi_read_opt_str(bytes, &mut pos)?;
            let metered = abi_read_u8(bytes, &mut pos)? != 0;
            host_effects.push(FrontendHostEffect {
                eff,
                op,
                params,
                ret,
                purity,
                import_module,
                import_name,
                metered,
            });
        }

        let opq_len = abi_read_uleb(bytes, &mut pos)? as usize;
        let mut host_opaque_types = Vec::with_capacity(opq_len);
        for _ in 0..opq_len {
            host_opaque_types.push(abi_read_str(bytes, &mut pos)?);
        }
        if pos != bytes.len() {
            return Err("trailing bytes in mimoid.abi.v1 payload".to_owned());
        }
        Ok(Self {
            exports,
            ctors,
            host_effects,
            host_opaque_types,
        })
    }
}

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

/// Compiles a language-neutral `mcore-ir v1` binary (`MCOR`) document into the selected target artifact.
pub fn compile_mcore_binary(
    bytes: &[u8],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let mut prof_ctx = opts
        .enable_profiling
        .then(|| (ProfileTimer::start(), PassTimingUs::default()));
    let module = profiler::measure_slot_us(
        prof_ctx.as_mut().map(|(_, t)| &mut t.frontend_decode_us),
        || frontend_ir::parse_frontend_core_binary(bytes),
    )
    .map_err(|msg| CompileError::classify_message(CompileErrorKind::Decode, msg))?;
    compile_frontend_core_with_profile(&module, opts, prof_ctx)
}

/// Compiles a single `FrontendCoreModule` (`mcore-ir v1` or `v2`) into the selected target artifact.
pub fn compile_frontend_core(
    module: &frontend_ir::FrontendCoreModule,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let prof_ctx = opts
        .enable_profiling
        .then(|| (ProfileTimer::start(), PassTimingUs::default()));
    compile_frontend_core_with_profile(module, opts, prof_ctx)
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

    for m in modules {
        m.validate()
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
        for f in &m.funcs {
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

fn prepare_codegen_ir(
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
        profiler::measure_slot_us(timings.map(|t| &mut t.backend_codegen_us), || {
            wasm::collect_wasm_host_imports(ssa, module)
        })
    });
    mssa::compact_cfg(ssa);
    (abi, wasm_imports)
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
    let simd_width = if effective_opt && opts.enable_simd {
        Some(match opts.target {
            TargetTriple::X86_64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxMusl => {
                mssa::SimdWidth::W256
            }
            _ => mssa::SimdWidth::W128,
        })
    } else {
        None
    };
    let mut ssa = mssa::lower_to_ssa_profiled_with_worklist_and_simd(
        &core,
        effective_opt,
        &mut stats,
        prof_ctx.as_mut().map(|(_, t)| t),
        opts.limits.metering == MeteringMode::Disabled,
        simd_width,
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
        mssa::analyze_local_allocs(&mut ssa, &mut stats);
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
            | TargetTriple::X86_64UnknownLinuxMusl => {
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

const fn abi_val_tag(vt: ValType) -> u8 {
    match vt {
        ValType::Scalar => 0,
        ValType::HeapPtr => 1,
        ValType::SmallInt => 2,
        ValType::Unknown => 3,
        ValType::HostOpaque => 4,
        ValType::Float64 => 5,
        ValType::Bytes => 6,
        ValType::Simd128 => 7,
        ValType::Simd256 => 8,
    }
}

fn abi_decode_val(tag: u8) -> Result<ValType, String> {
    match tag {
        0 => Ok(ValType::Scalar),
        1 => Ok(ValType::HeapPtr),
        2 => Ok(ValType::SmallInt),
        3 => Ok(ValType::Unknown),
        4 => Ok(ValType::HostOpaque),
        5 => Ok(ValType::Float64),
        6 => Ok(ValType::Bytes),
        7 => Ok(ValType::Simd128),
        8 => Ok(ValType::Simd256),
        other => Err(format!("invalid abi ValType tag {other}")),
    }
}

fn abi_write_uleb(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

fn abi_write_str(s: &str, out: &mut Vec<u8>) {
    abi_write_uleb(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

fn abi_write_opt_str(s: Option<&str>, out: &mut Vec<u8>) {
    match s {
        Some(v) => {
            out.push(1);
            abi_write_str(v, out);
        }
        None => out.push(0),
    }
}

fn abi_read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, String> {
    let b = *bytes
        .get(*pos)
        .ok_or_else(|| "unexpected EOF in mimoid.abi.v1".to_owned())?;
    *pos += 1;
    Ok(b)
}

fn abi_read_uleb(bytes: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut res = 0u64;
    let mut shift = 0u32;
    loop {
        let b = abi_read_u8(bytes, pos)?;
        if shift >= 64 {
            return Err("ULEB128 overflow in mimoid.abi.v1".to_owned());
        }
        res |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(res);
        }
        shift += 7;
    }
}

fn abi_read_str(bytes: &[u8], pos: &mut usize) -> Result<String, String> {
    let len = abi_read_uleb(bytes, pos)? as usize;
    let end = pos
        .checked_add(len)
        .ok_or_else(|| "string length overflow in mimoid.abi.v1".to_owned())?;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| "truncated string in mimoid.abi.v1".to_owned())?;
    *pos = end;
    std::str::from_utf8(slice)
        .map(str::to_owned)
        .map_err(|e| format!("invalid UTF-8 in mimoid.abi.v1: {e}"))
}

fn abi_read_opt_str(bytes: &[u8], pos: &mut usize) -> Result<Option<String>, String> {
    match abi_read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => abi_read_str(bytes, pos).map(Some),
        other => Err(format!("invalid opt bool {other} in mimoid.abi.v1")),
    }
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn version_is_non_empty() {
        assert!(!version().is_empty());
    }
}
