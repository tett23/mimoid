//! `mimoid`: a compiler backend specialized for functional programming languages.

pub mod builtins;
pub mod component;
#[cfg(feature = "emet-frontend")]
pub mod emet;
pub mod frontend_ir;
#[cfg(feature = "emet-frontend")]
pub mod json;
pub mod mcore;
pub mod mssa;
pub mod native;
pub mod wasm;

#[cfg(feature = "emet-frontend")]
pub use emet::ast;

use std::fmt;

pub use builtins::ValType;
pub use mcore::OptimizationStats;
pub use native::{NativeCodeMetrics, measure_aarch64_text_metrics};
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
}

impl EmitKind {
    /// Parses `--emit` flag values (`auto`, `exe`, `obj`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "exe" => Ok(Self::Exe),
            "obj" => Ok(Self::Obj),
            _ => Err(format!(
                "unsupported emit kind '{s}' (expected auto|exe|obj)"
            )),
        }
    }
}

/// Compilation options for `mimoid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileOptions {
    pub tail_call_mode: TailCallMode,
    pub optimize: bool,
    pub target: TargetTriple,
    pub emit: EmitKind,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            tail_call_mode: TailCallMode::ReturnCall,
            optimize: true,
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::Auto,
        }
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
}

/// Errors produced during AST decoding, lowering, optimization, or Wasm emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub message: String,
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
    let module = frontend_ir::parse_frontend_core_binary(bytes)
        .map_err(|message| CompileError { message })?;
    compile_frontend_core(&module, opts)
}

/// Compiles a single `FrontendCoreModule` (`mcore-ir v1`) into the selected target artifact.
pub fn compile_frontend_core(
    module: &frontend_ir::FrontendCoreModule,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let program = frontend_ir::lower_frontend_core(module).map_err(|e| CompileError {
        message: e.to_string(),
    })?;
    compile_core_program(program, opts)
}

/// Compiles one or more `FrontendCoreModule`s (`mcore-ir v1`) into the selected target artifact.
pub fn compile_frontend_cores(
    modules: &[frontend_ir::FrontendCoreModule],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let mut merged_funcs = Vec::new();
    let mut merged_ctors = builtins::default_ctors();
    for m in modules {
        let lowered = frontend_ir::lower_frontend_core(m).map_err(|e| CompileError {
            message: e.to_string(),
        })?;
        merged_ctors.extend(lowered.ctors);
        merged_funcs.extend(lowered.funcs);
    }
    compile_core_program(
        mcore::CoreProgram {
            funcs: merged_funcs,
            ctors: merged_ctors,
        },
        opts,
    )
}

fn compile_core_program(
    program: mcore::CoreProgram,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let (core, mut stats) = mcore::optimize_core_program(program, opts.optimize);
    let mcore_ir = core.to_string();
    let mut ssa =
        mssa::lower_to_ssa(&core, opts.optimize, &mut stats).map_err(|e| CompileError {
            message: e.to_string(),
        })?;
    mssa::lower_trampolines(&mut ssa, opts.target, opts.tail_call_mode, &mut stats);
    let mssa_ir = ssa.to_string();
    let artifact = match opts.target {
        TargetTriple::Wasm32UnknownUnknown => wasm::emit_wasm(&ssa, opts.tail_call_mode),
        TargetTriple::Wasm32Wasip1 => wasm::emit_wasm_wasip1(&ssa, opts.tail_call_mode),
        TargetTriple::Wasm32Wasip2 => component::emit_component(&ssa, opts.tail_call_mode),
        TargetTriple::Aarch64AppleDarwin
        | TargetTriple::Aarch64UnknownLinuxGnu
        | TargetTriple::X86_64UnknownLinuxGnu
        | TargetTriple::X86_64UnknownLinuxMusl => native::emit_native(&ssa, opts.target, opts.emit),
    }
    .map_err(|e| CompileError {
        message: e.to_string(),
    })?;
    let wasm = match opts.target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => artifact.clone(),
        _ => Vec::new(),
    };
    Ok(CompileOutput {
        target: opts.target,
        artifact,
        wasm,
        mcore_ir,
        mssa_ir,
        stats,
    })
}

/// Compiles an Emet AST JSON (produced by `peg-hs` over `grammar/Emet.hpeg`) into a WebAssembly module.
#[cfg(feature = "emet-frontend")]
pub fn compile_ast_json(json: &str, opts: &CompileOptions) -> Result<CompileOutput, CompileError> {
    let module = ast::parse_module_json(json).map_err(|e| CompileError {
        message: e.to_string(),
    })?;
    compile_modules(&[module], opts)
}

/// Compiles one or more pre-parsed Emet AST modules (imported modules followed by the entry module).
#[cfg(feature = "emet-frontend")]
pub fn compile_modules(
    modules: &[ast::Module],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let fc = emet::lower_modules_to_frontend_core(modules).map_err(|e| CompileError {
        message: e.to_string(),
    })?;
    compile_frontend_core(&fc, opts)
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn version_is_non_empty() {
        assert!(!version().is_empty());
    }
}
