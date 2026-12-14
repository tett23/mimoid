//! Shared compiler CLI driver and standalone host executable linker for language frontends.

use crate::names::{ModuleInterface, NameEnv};
use crate::peghs::CstNode;
use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Numbers the link directories of one process, so that parallel links never share one.
static LINK_SEQ: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputEmit {
    Auto,
    Exe,
    Obj,
    StaticLib,
    SharedLib,
    Mcor,
}

fn parse_target(s: &str) -> Result<TargetTriple, String> {
    match s {
        "wasm32-unknown-unknown" => Ok(TargetTriple::Wasm32UnknownUnknown),
        "wasm32-wasip1" => Ok(TargetTriple::Wasm32Wasip1),
        "wasm32-wasip2" => Ok(TargetTriple::Wasm32Wasip2),
        "aarch64-apple-darwin" => Ok(TargetTriple::Aarch64AppleDarwin),
        "aarch64-unknown-linux-gnu" => Ok(TargetTriple::Aarch64UnknownLinuxGnu),
        "x86_64-unknown-linux-gnu" => Ok(TargetTriple::X86_64UnknownLinuxGnu),
        "x86_64-unknown-linux-musl" => Ok(TargetTriple::X86_64UnknownLinuxMusl),
        _ => Err(format!("unknown target triple '{s}'")),
    }
}

fn host_target() -> TargetTriple {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

/// Compile parsed `FrontendCoreModule`(s) into a standalone host-backed native executable
/// if `host_effects` are present, or direct `EmitKind::Exe` otherwise.
pub fn compile_to_host_native_exe(
    module: &FrontendCoreModule,
    target: TargetTriple,
    optimize: bool,
    out_path: &Path,
) -> Result<(), String> {
    let needs_host = !module.host_effects.is_empty();
    if !needs_host {
        let out = compile_frontend_core(
            module,
            &CompileOptions {
                optimize,
                target,
                emit: EmitKind::Exe,
                ..CompileOptions::default()
            },
        )
        .map_err(|e| format!("mimoid compile error: {e}"))?;
        write_exe_bytes(out_path, &out.artifact)?;
        return Ok(());
    }

    let entry_sym = if module.funcs.iter().any(|f| f.name == "mimoid_entry") {
        "mimoid_entry"
    } else {
        "main"
    };
    let out = compile_frontend_core(
        module,
        &CompileOptions {
            optimize,
            target,
            emit: EmitKind::StaticLib,
            host_dispatch: HostDispatchMode::ContextTable,
            ..CompileOptions::default()
        },
    )
    .map_err(|e| format!("mimoid compile error: {e}"))?;

    let tmp = std::env::temp_dir().join(format!(
        "mimoid_lang_link_{}_{}",
        std::process::id(),
        LINK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&tmp).map_err(|e| format!("mkdir failed: {e}"))?;
    let lib_a = tmp.join("libmod.a");
    let shim_c = tmp.join("shim.c");
    fs::write(&lib_a, &out.artifact).map_err(|e| format!("write libmod.a failed: {e}"))?;
    let c_src = format!(
        r#"#include <stdint.h>
#include <stdio.h>

extern void __mimoid_set_host_ctx(void *user_data, void *dispatch_fn);
extern int64_t {entry_sym}(void);

static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc, int64_t *out_cost, int64_t *out_err) {{
    (void)ctx;
    (void)op_id;
    *out_cost = 0;
    *out_err = 0;
    if (argc >= 1 && argv[0] != 0) {{
        const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
        uint32_t len = *(const uint32_t *)(p + 8);
        fwrite(p + 16, 1, len, stdout);
    }}
    return 0;
}}

int main(void) {{
    __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
    {entry_sym}();
    return 0;
}}
"#
    );
    fs::write(&shim_c, c_src).map_err(|e| format!("write shim.c failed: {e}"))?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir out parent failed: {e}"))?;
    }
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let status = Command::new(&cc)
        .args(["-O2"])
        .arg(&shim_c)
        .arg(&lib_a)
        .arg("-o")
        .arg(out_path)
        .status()
        .map_err(|e| format!("failed to spawn C linker '{cc}': {e}"))?;
    let _ = fs::remove_dir_all(&tmp);
    if !status.success() {
        return Err(format!("C linker failed with status {status}"));
    }
    Ok(())
}

fn write_exe_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    fs::write(path, bytes).map_err(|e| format!("write failed: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .map_err(|e| format!("metadata failed: {e}"))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).map_err(|e| format!("chmod failed: {e}"))?;
    }
    Ok(())
}

/// Prefix a `compile_source` error with its file (ADR 0051): `<file>:<line>:<col>: ...`
/// when the error starts with a position, `<file>: ...` otherwise.
#[must_use]
pub fn with_source_path(path: &Path, err: &str) -> String {
    let digits = err.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && err.as_bytes().get(digits) == Some(&b':') {
        format!("{}:{err}", path.display())
    } else {
        format!("{}: {err}", path.display())
    }
}

/// Execute the standard compiler CLI for a `languages/<lang>` binary whose frontend lowers
/// each input on its own: `compile_source(path, source, is_entry)` converts one source file
/// into a `FrontendCoreModule`. Frontends not yet migrated to ADR 0052 use this.
pub fn run_compiler_cli<F, D>(lang: &str, compile_source: F, dump_cst_fn: D) -> !
where
    F: Fn(&Path, &str, bool) -> Result<FrontendCoreModule, String>,
    D: Fn(&str) -> Result<String, String>,
{
    let compile_all = |inputs: &[(PathBuf, String)]| {
        inputs
            .iter()
            .enumerate()
            .map(|(idx, (p, src))| {
                compile_source(p, src, idx == 0).map_err(|e| with_source_path(p, &e))
            })
            .collect::<Result<Vec<_>, String>>()
    };
    exit_with(lang, run_inner(lang, compile_all, dump_cst_fn))
}

/// A frontend that resolves names against all inputs (ADR 0052).
#[derive(Clone, Copy)]
pub struct ModuleFrontend {
    /// Parse one source file into its CST.
    pub parse: fn(&str) -> Result<CstNode, String>,
    /// Collect the modules and names one input defines, before any input is lowered.
    pub collect_interface: fn(&Path, &CstNode, usize) -> Result<ModuleInterface, String>,
    /// Lower one input: `(path, cst, input_index, is_entry, env)`.
    pub compile_source:
        fn(&Path, &CstNode, usize, bool, &NameEnv) -> Result<FrontendCoreModule, String>,
    /// Render the CST of one source file for `--dump-cst`.
    pub dump_cst: fn(&str) -> Result<String, String>,
}

/// Compile a whole program in two phases (ADR 0052): parse every input, collect every
/// interface, merge them into one `NameEnv`, then lower each input against it. The first
/// input is the entry. Errors carry the source path (ADR 0051).
pub fn compile_program<P, S>(
    frontend: &ModuleFrontend,
    inputs: &[(P, S)],
) -> Result<Vec<FrontendCoreModule>, String>
where
    P: AsRef<Path>,
    S: AsRef<str>,
{
    let csts = inputs
        .iter()
        .map(|(p, src)| {
            (frontend.parse)(src.as_ref()).map_err(|e| with_source_path(p.as_ref(), &e))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let interfaces = inputs
        .iter()
        .zip(&csts)
        .enumerate()
        .map(|(idx, ((p, _), cst))| {
            (frontend.collect_interface)(p.as_ref(), cst, idx)
                .map_err(|e| with_source_path(p.as_ref(), &e))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let env = NameEnv::from_interfaces(&interfaces);
    inputs
        .iter()
        .zip(&csts)
        .enumerate()
        .map(|(idx, ((p, _), cst))| {
            (frontend.compile_source)(p.as_ref(), cst, idx, idx == 0, &env)
                .map_err(|e| with_source_path(p.as_ref(), &e))
        })
        .collect()
}

/// Execute the standard compiler CLI with the two-phase driver of [`compile_program`].
pub fn run_module_compiler_cli(lang: &str, frontend: &ModuleFrontend) -> ! {
    let compile_all = |inputs: &[(PathBuf, String)]| compile_program(frontend, inputs);
    exit_with(lang, run_inner(lang, compile_all, frontend.dump_cst))
}

fn exit_with(lang: &str, res: Result<(), String>) -> ! {
    if let Err(msg) = res {
        eprintln!("{lang}: {msg}");
        exit(1);
    }
    exit(0);
}

fn run_inner<F, D>(lang: &str, compile_all: F, dump_cst_fn: D) -> Result<(), String>
where
    F: Fn(&[(PathBuf, String)]) -> Result<Vec<FrontendCoreModule>, String>,
    D: Fn(&str) -> Result<String, String>,
{
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!(
            "usage: mimoid-{lang} <main_src> [<dep_src> ...] -o <out> [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib|mcor>] [--dump-cst] [--dump-mcore] [--dump-mssa] [--stats] [--no-opt]"
        );
        return if args.is_empty() {
            Err("no input files".to_owned())
        } else {
            Ok(())
        };
    }

    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut out_path: Option<PathBuf> = None;
    let mut target = host_target();
    let mut emit = OutputEmit::Auto;
    let mut optimize = true;
    let mut dump_cst = false;
    let mut dump_mcore = false;
    let mut dump_mssa = false;
    let mut show_stats = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" => {
                i += 1;
                let p = args.get(i).ok_or("missing path after -o")?;
                out_path = Some(PathBuf::from(p));
            }
            "--target" => {
                i += 1;
                let t = args.get(i).ok_or("missing triple after --target")?;
                target = parse_target(t)?;
            }
            "--emit" => {
                i += 1;
                let e = args.get(i).ok_or("missing kind after --emit")?;
                emit = match e.as_str() {
                    "auto" => OutputEmit::Auto,
                    "exe" => OutputEmit::Exe,
                    "obj" => OutputEmit::Obj,
                    "staticlib" => OutputEmit::StaticLib,
                    "sharedlib" => OutputEmit::SharedLib,
                    "mcor" => OutputEmit::Mcor,
                    other => return Err(format!("unknown emit kind '{other}'")),
                };
            }
            "--no-opt" => optimize = false,
            "--dump-cst" => dump_cst = true,
            "--dump-mcore" => dump_mcore = true,
            "--dump-mssa" => dump_mssa = true,
            "--stats" => show_stats = true,
            s if s.starts_with('-') => return Err(format!("unknown flag '{s}'")),
            p => inputs.push(PathBuf::from(p)),
        }
        i += 1;
    }

    if inputs.is_empty() {
        return Err("missing input source file(s)".to_owned());
    }

    if dump_cst {
        for p in &inputs {
            let src = fs::read_to_string(p)
                .map_err(|e| format!("failed to read '{}': {e}", p.display()))?;
            println!("=== CST {} ===", p.display());
            print!("{}", dump_cst_fn(&src)?);
        }
        if out_path.is_none() {
            return Ok(());
        }
    }

    let out_p = out_path.ok_or("missing required -o <output>")?;

    let sources = inputs
        .iter()
        .map(|p| {
            fs::read_to_string(p)
                .map(|src| (p.clone(), src))
                .map_err(|e| format!("failed to read '{}': {e}", p.display()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mods = compile_all(&sources)?;

    let linked = if mods.len() == 1 {
        mods.into_iter().next().unwrap()
    } else {
        link_frontend_modules(&mods).map_err(|e| format!("module link error: {e}"))?
    };

    if emit == OutputEmit::Mcor {
        let bytes = linked.to_binary_bytes();
        if let Some(parent) = out_p.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        fs::write(&out_p, bytes).map_err(|e| format!("write failed: {e}"))?;
        return Ok(());
    }

    if (emit == OutputEmit::Auto || emit == OutputEmit::Exe)
        && matches!(
            target,
            TargetTriple::Aarch64AppleDarwin
                | TargetTriple::Aarch64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxMusl
        )
        && !linked.host_effects.is_empty()
        && !dump_mcore
        && !dump_mssa
        && !show_stats
    {
        return compile_to_host_native_exe(&linked, target, optimize, &out_p);
    }

    let mim_emit = match emit {
        OutputEmit::Auto => EmitKind::Auto,
        OutputEmit::Exe => EmitKind::Exe,
        OutputEmit::Obj => EmitKind::Obj,
        OutputEmit::StaticLib => EmitKind::StaticLib,
        OutputEmit::SharedLib => EmitKind::SharedLib,
        OutputEmit::Mcor => unreachable!(),
    };
    let out = compile_frontend_core(
        &linked,
        &CompileOptions {
            optimize,
            target,
            emit: mim_emit,
            emit_ir_dumps: dump_mcore || dump_mssa,
            ..CompileOptions::default()
        },
    )
    .map_err(|e| format!("mimoid compile error: {e}"))?;

    if dump_mcore {
        println!("{}", out.mcore_ir);
    }
    if dump_mssa {
        println!("{}", out.mssa_ir);
    }
    if show_stats {
        eprintln!("{:?}", out.stats);
    }
    if matches!(emit, OutputEmit::Auto | OutputEmit::Exe)
        && matches!(
            target,
            TargetTriple::Aarch64AppleDarwin
                | TargetTriple::Aarch64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxGnu
                | TargetTriple::X86_64UnknownLinuxMusl
        )
    {
        write_exe_bytes(&out_p, &out.artifact)?;
    } else {
        if let Some(parent) = out_p.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        fs::write(&out_p, &out.artifact).map_err(|e| format!("write failed: {e}"))?;
    }
    Ok(())
}
