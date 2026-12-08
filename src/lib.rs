//! `mimoid`: a compiler backend specialized for functional programming languages.

pub mod ast;
pub mod builtins;
pub mod component;
pub mod json;
pub mod mcore;
pub mod mssa;
pub mod native;
pub mod wasm;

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

/// Compiles an Emet AST JSON (produced by `peg-hs` over `grammar/Emet.hpeg`) into a WebAssembly module.
pub fn compile_ast_json(json: &str, opts: &CompileOptions) -> Result<CompileOutput, CompileError> {
    let module = ast::parse_module_json(json).map_err(|e| CompileError {
        message: e.to_string(),
    })?;
    compile_modules(&[module], opts)
}

/// Compiles one or more pre-parsed Emet AST modules (imported modules followed by the entry module).
pub fn compile_modules(
    modules: &[ast::Module],
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let mut merged_decls = Vec::new();
    let last_idx = modules.len().saturating_sub(1);
    for (idx, m) in modules.iter().enumerate() {
        if idx < last_idx {
            let scoped = mangle_private_decls(m, idx);
            merged_decls.extend(scoped.decls);
        } else {
            merged_decls.extend(m.decls.iter().cloned());
        }
    }
    let merged = ast::Module {
        decls: merged_decls,
    };
    let (core, mut stats) =
        mcore::elaborate_and_optimize(&merged, opts.optimize).map_err(|e| CompileError {
            message: e.to_string(),
        })?;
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

fn mangle_private_decls(module: &ast::Module, mod_idx: usize) -> ast::Module {
    use std::collections::{BTreeMap, BTreeSet};

    let mut pub_names = BTreeSet::new();
    let mut all_fn_names = BTreeSet::new();
    for d in &module.decls {
        match d {
            ast::Decl::Sig(s) => {
                all_fn_names.insert(s.name.clone());
                if s.is_pub {
                    pub_names.insert(s.name.clone());
                }
            }
            ast::Decl::Eq(e) => {
                all_fn_names.insert(e.name.clone());
            }
            _ => {}
        }
    }
    let mut rename_map = BTreeMap::new();
    for name in all_fn_names {
        if !pub_names.contains(&name) {
            rename_map.insert(name.clone(), format!("__m{mod_idx}_{name}"));
        }
    }
    if rename_map.is_empty() {
        return module.clone();
    }
    let decls = module
        .decls
        .iter()
        .map(|d| match d {
            ast::Decl::Sig(s) => {
                let mut s2 = s.clone();
                if let Some(new_name) = rename_map.get(&s2.name) {
                    s2.name = new_name.clone();
                }
                ast::Decl::Sig(s2)
            }
            ast::Decl::Eq(e) => ast::Decl::Eq(rename_eq(e, &rename_map)),
            other => other.clone(),
        })
        .collect();
    ast::Module { decls }
}

fn rename_eq(
    eq: &ast::Equation,
    map: &std::collections::BTreeMap<String, String>,
) -> ast::Equation {
    let mut out = eq.clone();
    if let Some(new_name) = map.get(&out.name) {
        out.name = new_name.clone();
    }
    out.rhs = rename_rhs(&out.rhs, map);
    out.wheres = out
        .wheres
        .iter()
        .map(|b| match b {
            ast::Binding::Eq(sub) => {
                let mut sub2 = sub.clone();
                sub2.rhs = rename_rhs(&sub2.rhs, map);
                ast::Binding::Eq(sub2)
            }
            other => other.clone(),
        })
        .collect();
    out
}

fn rename_rhs(rhs: &ast::Rhs, map: &std::collections::BTreeMap<String, String>) -> ast::Rhs {
    match rhs {
        ast::Rhs::Plain(e) => ast::Rhs::Plain(rename_expr(e, map)),
        ast::Rhs::Guarded(gs) => ast::Rhs::Guarded(
            gs.iter()
                .map(|g| ast::GuardBranch {
                    cond: g.cond.as_ref().map(|c| rename_expr(c, map)),
                    body: rename_expr(&g.body, map),
                    wheres: g.wheres.clone(),
                })
                .collect(),
        ),
    }
}

fn rename_expr(expr: &ast::Expr, map: &std::collections::BTreeMap<String, String>) -> ast::Expr {
    match expr {
        ast::Expr::Var { module: None, name } => ast::Expr::Var {
            module: None,
            name: map.get(name).cloned().unwrap_or_else(|| name.clone()),
        },
        ast::Expr::Neg(e) => ast::Expr::Neg(Box::new(rename_expr(e, map))),
        ast::Expr::Bin { op, left, right } => ast::Expr::Bin {
            op: op.clone(),
            left: Box::new(rename_expr(left, map)),
            right: Box::new(rename_expr(right, map)),
        },
        ast::Expr::App { func, args } => ast::Expr::App {
            func: Box::new(rename_expr(func, map)),
            args: args.iter().map(|a| rename_expr(a, map)).collect(),
        },
        ast::Expr::Ternary {
            cond,
            then_br,
            else_br,
        } => ast::Expr::Ternary {
            cond: Box::new(rename_expr(cond, map)),
            then_br: Box::new(rename_expr(then_br, map)),
            else_br: Box::new(rename_expr(else_br, map)),
        },
        ast::Expr::Case { scrutinee, alts } => ast::Expr::Case {
            scrutinee: Box::new(rename_expr(scrutinee, map)),
            alts: alts
                .iter()
                .map(|a| ast::Alt {
                    pat: a.pat.clone(),
                    rhs: rename_rhs(&a.rhs, map),
                    wheres: a.wheres.clone(),
                })
                .collect(),
        },
        ast::Expr::List(es) => ast::Expr::List(es.iter().map(|e| rename_expr(e, map)).collect()),
        ast::Expr::Tuple(es) => ast::Expr::Tuple(es.iter().map(|e| rename_expr(e, map)).collect()),
        ast::Expr::Rec {
            module,
            name,
            fields,
        } => ast::Expr::Rec {
            module: module.clone(),
            name: name.clone(),
            fields: fields
                .iter()
                .map(|(k, e)| (k.clone(), rename_expr(e, map)))
                .collect(),
        },
        ast::Expr::Perform { eff, op, args } => ast::Expr::Perform {
            eff: eff.clone(),
            op: op.clone(),
            args: args.iter().map(|a| rename_expr(a, map)).collect(),
        },
        ast::Expr::Handle {
            body,
            handlers,
            ret,
        } => ast::Expr::Handle {
            body: Box::new(rename_expr(body, map)),
            handlers: handlers
                .iter()
                .map(|h| ast::HandlerClause {
                    op: h.op.clone(),
                    pats: h.pats.clone(),
                    body: rename_expr(&h.body, map),
                })
                .collect(),
            ret: ret.as_ref().map(|r| {
                Box::new(ast::ReturnClause {
                    pat: r.pat.clone(),
                    body: rename_expr(&r.body, map),
                })
            }),
        },
        ast::Expr::Resume(e) => ast::Expr::Resume(Box::new(rename_expr(e, map))),
        ast::Expr::Assume { pred, body } => ast::Expr::Assume {
            pred: Box::new(rename_expr(pred, map)),
            body: Box::new(rename_expr(body, map)),
        },
        other => other.clone(),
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
