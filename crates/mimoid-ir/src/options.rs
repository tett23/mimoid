use std::collections::BTreeSet;

use crate::builtins::ValType;
use crate::frontend_ir::FrontendHostEffect;
use crate::mcore::{self, Purity};
use crate::mssa::{self, ConcurrencyMode};

/// Default host import module name for Wasm targets.
pub const DEFAULT_HOST_IMPORT_MODULE: &str = "golem_host";

/// Stack bytes a native entry or exported function runs on (ADR 0182): 1 GiB, reserved
/// per thread and committed on touch.
pub const DEFAULT_RUN_STACK_BYTES: u64 = 1 << 30;
/// Inaccessible bytes at the low end of the reserved stack (ADR 0182).
pub const RUN_STACK_GUARD_BYTES: u64 = 1 << 20;
/// Smallest nonzero `run_stack_bytes` (ADR 0182).
pub const MIN_RUN_STACK_BYTES: u64 = 2 << 20;
/// Nonzero `run_stack_bytes` must be a multiple of this (ADR 0182): every page size of the
/// targets (4 KiB, 16 KiB, 64 KiB) divides it.
pub const RUN_STACK_ALIGN_BYTES: u64 = 64 << 10;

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
    X86_64PcWindowsGnu,
    X86_64PcWindowsMsvc,
}

impl TargetTriple {
    /// All nine Tier-1 targets in canonical order.
    #[must_use]
    pub const fn all() -> [Self; 9] {
        [
            Self::Wasm32UnknownUnknown,
            Self::Wasm32Wasip1,
            Self::Wasm32Wasip2,
            Self::Aarch64AppleDarwin,
            Self::Aarch64UnknownLinuxGnu,
            Self::X86_64UnknownLinuxGnu,
            Self::X86_64UnknownLinuxMusl,
            Self::X86_64PcWindowsGnu,
            Self::X86_64PcWindowsMsvc,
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
            "x86_64-pc-windows-gnu" => Ok(Self::X86_64PcWindowsGnu),
            "x86_64-pc-windows-msvc" => Ok(Self::X86_64PcWindowsMsvc),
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
            Self::X86_64PcWindowsGnu => "x86_64-pc-windows-gnu",
            Self::X86_64PcWindowsMsvc => "x86_64-pc-windows-msvc",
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
                | Self::X86_64PcWindowsGnu
                | Self::X86_64PcWindowsMsvc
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
            Self::X86_64PcWindowsGnu | Self::X86_64PcWindowsMsvc => "obj",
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

/// Wasm tail-call lowering strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TailCallMode {
    #[default]
    ReturnCall,
    PlainCall,
}

/// Identical code folding mode for the native linker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IcfMode {
    #[default]
    None,
    Safe,
}

/// Linker options embedded in [`CompileOptions`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeLinkOptions {
    pub link_inputs: Vec<String>,
    pub library_paths: Vec<String>,
    pub libraries: Vec<String>,
    pub gc_sections: bool,
    pub icf: IcfMode,
    pub syslibroot: Option<String>,
}

/// Who provides the host effects whose name starts with `rt_` in a `wasm32-wasip1` executable
/// (ADR 0196). Other outputs always import them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RtHostEffects {
    /// The host, through the import module of each effect.
    #[default]
    Import,
    /// The module itself, through the functions of WASI Preview 1.
    Wasi,
}

/// How a Wasm module evaluates programs that are deeper than the stack (ADR 0301).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WasmStackMode {
    /// On the stack that the host gives.
    #[default]
    Host,
    /// On the stack of the host, with frames moved to the heap when it gets deep.
    Heap,
}

/// When `WasmStackMode::Heap` moves frames (ADR 0301).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasmSuspendSettings {
    /// The number of calls that wait for a result at which a function suspends.
    pub limit: u32,
    /// Exports the numbers of written frames and bytes.
    pub count_frames: bool,
}

impl WasmSuspendSettings {
    /// In a Web Worker of WebKit, a function with 60 live locals overflowed the stack with a
    /// limit of 100 and ran with 75. The limit leaves more than twice the room.
    pub const DEFAULT: Self = Self {
        limit: 30,
        count_frames: false,
    };
}

impl Default for WasmSuspendSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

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
    pub link_options: NativeLinkOptions,
    /// Vectorizes loops automatically (ADR 0098). Off by default for now because the pass can
    /// change the result of a loop; it goes back on once the verified fix lands
    /// (<https://github.com/tett23/mimoid/issues/123>).
    pub enable_simd: bool,
    pub concurrency: ConcurrencyMode,
    /// Stack bytes native entries and exported functions run on (ADR 0182). `0` keeps the
    /// caller's stack. Nonzero values must be at least 2 MiB and a multiple of 64 KiB.
    pub run_stack_bytes: u64,
    /// When the cycle collection starts (ADR 0209). For tests; programs keep the default.
    #[doc(hidden)]
    pub cycle_settings: crate::cycle_rt::CycleSettings,
    /// Who provides the `rt_` host effects of a `wasm32-wasip1` executable (ADR 0196).
    pub rt_host_effects: RtHostEffects,
    /// Reports runtime failures from a native `Obj` or `StaticLib` like an executable: writes the
    /// message to stderr and exits with `MIMOID_EXIT_RUNTIME_ERROR`. Off by default, because it
    /// ends the host process (ADR 0234).
    pub exit_on_runtime_failure: bool,
    /// Where a single-threaded Wasm module keeps the frames of deep evaluation (ADR 0301).
    pub wasm_stack: WasmStackMode,
    /// When frames move to the heap (ADR 0301). For tests; programs keep the default.
    #[doc(hidden)]
    pub wasm_suspend: WasmSuspendSettings,
    /// Uses the 15-word safepoint thread state (`MASK`, `HOLD`, `THREAD`, `EXC_ASYNC` after the
    /// default 11 words) plus a shared non-swapped request mark word at the end of the native data
    /// section (root ADR 0250, 0459).
    pub safepoints: bool,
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
            link_options: NativeLinkOptions::default(),
            enable_simd: false, // Temporary: issue #123.
            concurrency: ConcurrencyMode::SingleThread,
            run_stack_bytes: DEFAULT_RUN_STACK_BYTES,
            cycle_settings: crate::cycle_rt::CycleSettings::default(),
            rt_host_effects: RtHostEffects::Import,
            exit_on_runtime_failure: false,
            wasm_stack: WasmStackMode::Host,
            wasm_suspend: WasmSuspendSettings::DEFAULT,
            safepoints: false,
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

    /// Whether the runtime of this output reclaims the cycles of recursive bindings (ADR 0209):
    /// single-threaded WebAssembly, and single-threaded native libraries that release values.
    /// Every other output keeps the cells of recursive bindings immortal.
    #[must_use]
    pub const fn reclaims_cycles(&self) -> bool {
        if self.cycle_settings.off || matches!(self.concurrency, ConcurrencyMode::MultiThread) {
            return false;
        }
        match self.target {
            TargetTriple::Aarch64AppleDarwin
            | TargetTriple::Aarch64UnknownLinuxGnu
            | TargetTriple::X86_64UnknownLinuxGnu
            | TargetTriple::X86_64UnknownLinuxMusl => matches!(
                self.emit,
                EmitKind::Obj | EmitKind::StaticLib | EmitKind::SharedLib
            ),
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => {
                matches!(self.emit, EmitKind::Obj | EmitKind::StaticLib)
            }
            // Executables release values too.
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2 => true,
        }
    }

    /// Whether mutable cells and arrays are candidates of the collection, too (ADR 0209).
    #[must_use]
    pub const fn counts_mutable_cells(&self) -> bool {
        self.cycle_settings.refs && self.reclaims_cycles()
    }

    /// Checks `wasm_stack` (ADR 0301): `Heap` needs a single-threaded Wasm target.
    pub fn check_wasm_stack(&self) -> Result<(), String> {
        if self.wasm_stack == WasmStackMode::Heap
            && (self.target.is_native() || self.concurrency == ConcurrencyMode::MultiThread)
        {
            return Err(
                "--wasm-stack heap needs a single-threaded Wasm target (ADR 0301)".to_owned(),
            );
        }
        Ok(())
    }

    /// Checks `run_stack_bytes` (ADR 0182): `0`, or at least 2 MiB and a multiple of 64 KiB.
    pub fn check_run_stack_bytes(&self) -> Result<(), String> {
        let bytes = self.run_stack_bytes;
        if bytes == 0
            || (bytes >= MIN_RUN_STACK_BYTES && bytes.is_multiple_of(RUN_STACK_ALIGN_BYTES))
        {
            Ok(())
        } else {
            Err(format!(
                "run_stack_bytes {bytes} must be 0, or at least {MIN_RUN_STACK_BYTES} and a \
                 multiple of {RUN_STACK_ALIGN_BYTES}"
            ))
        }
    }

    /// Checks `exit_on_runtime_failure` (ADR 0234): only executables, and `Obj` and `StaticLib` of
    /// the Darwin and Linux targets, can report runtime failures.
    pub fn check_exit_on_runtime_failure(&self) -> Result<(), String> {
        let unix = matches!(
            self.target,
            TargetTriple::Aarch64AppleDarwin
                | TargetTriple::Aarch64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxMusl
        );
        let windows = matches!(
            self.target,
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc
        );
        let supported = match self.emit {
            EmitKind::Auto | EmitKind::Exe => unix || windows,
            EmitKind::Obj | EmitKind::StaticLib => unix,
            EmitKind::SharedLib => false,
        };
        if supported || !self.exit_on_runtime_failure {
            Ok(())
        } else {
            Err(format!(
                "exit_on_runtime_failure does not support {:?} for {:?}",
                self.emit, self.target
            ))
        }
    }

    /// Stack bytes the native output switches to (ADR 0182): `run_stack_bytes` on the Darwin
    /// and Linux targets, and `0` (no switch) on Windows and Wasm.
    #[must_use]
    pub fn effective_run_stack_bytes(&self) -> u64 {
        match self.target {
            TargetTriple::Aarch64AppleDarwin
            | TargetTriple::Aarch64UnknownLinuxGnu
            | TargetTriple::X86_64UnknownLinuxGnu
            | TargetTriple::X86_64UnknownLinuxMusl => self.run_stack_bytes,
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2
            | TargetTriple::X86_64PcWindowsGnu
            | TargetTriple::X86_64PcWindowsMsvc => 0,
        }
    }

    /// Whether the output goes on after a runtime failure, with 0 as the result of the function
    /// that failed: a metered native library with [`TrapMode::StructuredError`]. Every other
    /// output stops (root ADR 0170).
    #[must_use]
    pub fn continues_after_failure(&self) -> bool {
        self.target.is_native()
            && !matches!(self.emit, EmitKind::Auto | EmitKind::Exe)
            && self.limits.metering != MeteringMode::Disabled
            && self.limits.trap_mode == TrapMode::StructuredError
    }
}

/// Native machine code instruction metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeCodeMetrics {
    pub total_insns: usize,
    pub mem_insns: usize,
    pub branch_insns: usize,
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
    /// Builds an [`AbiManifest`] from an [`mssa::SsaProgram`].
    #[must_use]
    pub fn from_ssa(ssa: &mssa::SsaProgram) -> Self {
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
        ValType::TaggedImm63 => 9,
        ValType::EffectWitness => panic!("effect witnesses are internal to mcore-ir"),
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
