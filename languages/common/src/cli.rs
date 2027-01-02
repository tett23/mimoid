//! Shared compiler CLI driver and standalone host executable linker for language frontends.

use crate::infer::Inference;
use crate::names::{ModuleInterface, NameEnv};
use crate::peghs::CstNode;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr};
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, RtHostEffects, TargetTriple, WasmStackMode,
    compile_frontend_core, link_frontend_modules,
};
use mimoid_proof::{ProofList, ProofMode, check_proofs};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;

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

/// The target this compiler runs on, which the CLI uses without `--target`.
#[must_use]
pub fn host_target() -> TargetTriple {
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
    compile_to_host_native_exe_with_options(
        module,
        &CompileOptions {
            optimize,
            target,
            ..CompileOptions::default()
        },
        out_path,
    )
}

/// [`compile_to_host_native_exe`] with the compile options taken from `base`: the target, the
/// optimization flag, and the other fields (such as `run_stack_bytes`, ADR 0182). The emit
/// kind, the host dispatch, and `exit_on_runtime_failure` are chosen here.
pub fn compile_to_host_native_exe_with_options(
    module: &FrontendCoreModule,
    base: &CompileOptions,
    out_path: &Path,
) -> Result<(), String> {
    let c = CLink::default();
    let proofs = ProofCheck::none();
    link_with_c(module, base, &c, CArtifact::Exe, out_path, &proofs)
}

/// The function of `handles.c` that carries out the host effect `op` (ADR 0196).
fn handle_function(op: &str) -> Option<&'static str> {
    Some(match op {
        "rt_hopen" => "h_open",
        "rt_hclose" => "h_close",
        "rt_hcheck" => "h_check",
        "rt_hwait" => "h_wait",
        "rt_monotonic_now" => "h_monotonic_now",
        "rt_realtime_now" => "h_realtime_now",
        "rt_handle_encoding" => "h_encoding",
        "rt_handle_set_encoding" => "h_set_encoding",
        "rt_hget_some_into" => "h_get",
        "rt_hput_bytes" => "h_put",
        "rt_arg_into" => "h_arg_into",
        "rt_env_into" => "h_env_into",
        _ => return None,
    })
}

/// The function of `threads.c` that carries out the host effect `op` (ADR 0216).
fn thread_function(op: &str) -> Option<&'static str> {
    Some(match op {
        "rt_thread_fork" => "t_fork",
        "rt_thread_self" => "t_number",
        "rt_thread_park" => "t_park",
        "rt_thread_unpark" => "t_unpark",
        "rt_thread_yield" => "t_yield",
        "rt_thread_delay" => "t_delay",
        "rt_thread_throw_to" => "t_throw_to",
        "rt_thread_get_mask" => "t_get_mask",
        "rt_thread_set_mask" => "t_set_mask",
        "rt_thread_raise_pending" => "t_raise_pending",
        "rt_thread_hold_delta" => "t_hold_delta",
        "rt_thread_get_exc_async" => "t_get_exc_async",
        "rt_thread_set_exc_async" => "t_set_exc_async",
        _ => return None,
    })
}

/// The function of `processes.c` that carries out the host effect `op` (ADR 0216).
fn process_function(op: &str) -> Option<&'static str> {
    Some(match op {
        "rt_proc_spawn" => "p_spawn",
        "rt_proc_wait" => "p_wait",
        "rt_proc_signal" => "p_signal",
        "rt_pipe" => "p_pipe",
        "rt_getpid" => "p_getpid",
        _ => return None,
    })
}

/// The function of `paths.c` that carries out the host effect `op` (ADR 0212).
fn path_function(op: &str) -> Option<&'static str> {
    Some(match op {
        "rt_path_stat" => "f_stat",
        "rt_path_access" => "f_access",
        "rt_path_mkdir" => "f_mkdir",
        "rt_koka_ensure_dir" => "f_koka_ensure_dir",
        "rt_path_unlink" => "f_unlink",
        "rt_path_rmdir" => "f_rmdir",
        "rt_path_rename" => "f_rename",
        "rt_path_chmod" => "f_chmod",
        "rt_path_symlink" => "f_symlink",
        "rt_path_copy" => "f_copy",
        "rt_dir_into" => "f_dir_into",
        "rt_readlink_into" => "f_readlink_into",
        "rt_realpath_into" => "f_realpath_into",
        "rt_cwd_into" => "f_cwd_into",
        "rt_chdir" => "f_chdir",
        "rt_home_into" => "f_home_into",
        _ => return None,
    })
}

/// What a program sees in an environment that has no threads and processes: the functions that
/// make or end one and `rt_thread_delay` are not supported, and nothing can wake the only thread
/// (ADR 0216).
#[must_use]
pub fn system_effect_without_c(op: &str) -> Option<i64> {
    Some(match op {
        "rt_thread_fork" | "rt_thread_delay" | "rt_proc_spawn" | "rt_proc_wait"
        | "rt_proc_signal" | "rt_pipe" | "rt_getpid" => -3,
        "rt_thread_self" => 1,
        "rt_thread_park" => -1,
        "rt_thread_unpark"
        | "rt_thread_yield"
        | "rt_thread_throw_to"
        | "rt_thread_get_mask"
        | "rt_thread_set_mask"
        | "rt_thread_raise_pending"
        | "rt_thread_hold_delta"
        | "rt_thread_get_exc_async"
        | "rt_thread_set_exc_async" => 0,
        _ => return None,
    })
}

/// Replaces the effects of threads and processes in `module` with [`system_effect_without_c`]: only an
/// executable that is linked with C has them. With `keep_delay`, the program can still sleep
/// (ADR 0216).
pub fn remove_system_effects(module: &mut FrontendCoreModule, keep_delay: bool) {
    let constant =
        |op: &str| system_effect_without_c(op).filter(|_| !keep_delay || op != "rt_thread_delay");
    if !module
        .host_effects
        .iter()
        .any(|h| constant(&h.op).is_some())
    {
        return;
    }
    // The library calls an effect in one function that does nothing else.
    for f in &mut module.funcs {
        if let FrontendExpr::HostCall { op, .. } = &f.body
            && let Some(n) = constant(op)
        {
            f.body = FrontendExpr::IntLit(n);
        }
    }
    module.host_effects.retain(|h| constant(&h.op).is_none());
}

/// The check of the proofs about a program, which runs while the program is compiled (root ADR
/// 0471).
struct ProofCheck(Cell<Option<JoinHandle<Result<String, String>>>>);

impl ProofCheck {
    fn none() -> Self {
        Self(Cell::new(None))
    }

    fn start(module: Arc<FrontendCoreModule>, list: ProofList, mode: ProofMode) -> Self {
        let check = move || match check_proofs(&module, &list, mode) {
            Ok(table) => Ok(table.report()),
            Err(e) => Err(format!("proof check failed:\n{e}")),
        };
        Self(Cell::new(Some(std::thread::spawn(check))))
    }

    /// Waits for the check and shows its result. Call this before the output is written: a
    /// program whose proofs fail has none.
    fn finish(&self) -> Result<(), String> {
        let Some(check) = self.0.take() else {
            return Ok(());
        };
        let report = check
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
        eprintln!("{report}");
        Ok(())
    }
}

/// What [`link_with_c`] makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CArtifact {
    Exe,
    SharedLib,
}

/// The function that starts a program.
const ENTRY: &str = "mimoid_entry";
/// The function that runs the action of a new thread, which `threads.c` calls (ADR 0216).
pub const THREAD_ENTRY: &str = "_hs_run_thread";

/// `module` as an executable, which must have an entry point (ADR 0284). Without C of its own, an
/// executable shows only the entry to C, so that no name of the source replaces a C function.
fn executable_module(module: &FrontendCoreModule, c: &CLink) -> Result<FrontendCoreModule, String> {
    if !module.funcs.iter().any(|f| f.name == ENTRY) {
        return Err("no entry point: the first source file has no main function".to_owned());
    }
    let mut module = module.clone();
    if *c == CLink::default() {
        for f in &mut module.funcs {
            f.is_pub = f.name == ENTRY || f.name == THREAD_ENTRY;
        }
    }
    Ok(module)
}

/// Compiles `module`, the C that carries out its host effects, and the C of `c`, and links
/// them with the C compiler after `proofs`.
fn link_with_c(
    module: &FrontendCoreModule,
    base: &CompileOptions,
    c: &CLink,
    artifact: CArtifact,
    out_path: &Path,
    proofs: &ProofCheck,
) -> Result<(), String> {
    let mut own;
    let module = if artifact == CArtifact::Exe {
        own = executable_module(module, c)?;
        if base.target.as_str().contains("windows") {
            remove_system_effects(&mut own, false);
        }
        &own
    } else {
        own = module.clone();
        remove_system_effects(&mut own, false);
        &own
    };
    let needs_host = !module.host_effects.is_empty() || *c != CLink::default();
    if !needs_host {
        let out = compile_frontend_core(
            module,
            &CompileOptions {
                emit: EmitKind::Exe,
                exit_on_runtime_failure: false,
                ..base.clone()
            },
        )
        .map_err(|e| format!("mimoid compile error: {e}"))?;
        proofs.finish()?;
        write_exe_bytes(out_path, &out.artifact)?;
        return Ok(());
    }

    let safepoints = base.safepoints
        || (artifact == CArtifact::Exe
            && module.source_lang.as_deref() == Some("haskell")
            && module
                .host_effects
                .iter()
                .any(|h| matches!(h.op.as_str(), "rt_thread_fork" | "rt_thread_throw_to"))
            && !base.target.as_str().starts_with("wasm32")
            && !base.target.as_str().contains("windows"));
    let out = compile_frontend_core(
        module,
        &CompileOptions {
            emit: EmitKind::StaticLib,
            host_dispatch: HostDispatchMode::ContextTable,
            // An executable must say why it stopped (ADR 0234).
            exit_on_runtime_failure: artifact == CArtifact::Exe,
            safepoints,
            ..base.clone()
        },
    )
    .map_err(|e| format!("mimoid compile error: {e}"))?;
    proofs.finish()?;

    let tmp = std::env::temp_dir().join(format!(
        "mimoid_lang_link_{}_{}",
        std::process::id(),
        LINK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&tmp).map_err(|e| format!("mkdir failed: {e}"))?;
    let lib_a = tmp.join("libmod.a");
    let shim_c = tmp.join("shim.c");
    fs::write(&lib_a, &out.artifact).map_err(|e| format!("write libmod.a failed: {e}"))?;
    let mut dispatch_arms = String::new();
    if module.host_effects.iter().any(|h| h.op == "rt_thread_fork") {
        dispatch_arms.push_str("    t_check_turn();\n");
    }
    let mut protos = String::new();
    let needs_fs = module.host_effects.iter().any(|he| {
        matches!(
            he.op.as_str(),
            "rt_does_file_exist" | "rt_path_is_symlink" | "rt_file_size" | "rt_read_file_into"
        )
    });
    let mut needs_handles = false;
    let mut needs_paths = false;
    let has_effect = |op: &str| module.host_effects.iter().any(|h| h.op == op);
    let has_threads = has_effect("rt_thread_fork");
    let has_processes = module
        .host_effects
        .iter()
        .any(|h| process_function(&h.op).is_some());
    let sleeps = has_threads || has_effect("rt_thread_delay");
    for (idx, he) in module.host_effects.iter().enumerate() {
        match he.op.as_str() {
            "rt_putstr" => {
                dispatch_arms.push_str(&format!(
                    r#"    if (op_id == {idx}) {{
        if (argc >= 1 && argv[0] != 0) {{
            const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
            uint32_t len = *(const uint32_t *)(p + 8);
            fwrite(p + 16, 1, len, stdout);
            fflush(stdout);
        }}
        return 0;
    }}
"#
                ));
            }
            "rt_does_file_exist" => {
                dispatch_arms.push_str(&format!(
                    r#"    if (op_id == {idx}) {{
        if (argc < 1 || argv[0] == 0) return 0;
        const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
        uint32_t len = *(const uint32_t *)(p + 8);
        if (len == 0 || memchr(p + 16, 0, len) != NULL) return 0;
        char stack_buf[4096];
        char *buf = (len < sizeof(stack_buf)) ? stack_buf : (char *)malloc((size_t)len + 1);
        if (!buf) return 0;
        memcpy(buf, p + 16, len);
        buf[len] = '\0';
        struct stat st;
        int64_t res = (stat(buf, &st) == 0 && S_ISREG(st.st_mode)) ? 1 : 0;
        if (buf != stack_buf) free(buf);
        return res;
    }}
"#
                ));
            }
            "rt_path_is_symlink" => {
                dispatch_arms.push_str(&format!(
                    r#"    if (op_id == {idx}) {{
#ifdef _WIN32
        return -3;
#else
        if (argc < 1 || argv[0] == 0) return -1;
        const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
        uint32_t len = *(const uint32_t *)(p + 8);
        if (len == 0 || memchr(p + 16, 0, len) != NULL) return -1;
        char stack_buf[4096];
        char *buf = (len < sizeof(stack_buf)) ? stack_buf : (char *)malloc((size_t)len + 1);
        if (!buf) return -3;
        memcpy(buf, p + 16, len);
        buf[len] = '\0';
        struct stat st;
        int64_t res;
        if (lstat(buf, &st) == 0) {{
            res = S_ISLNK(st.st_mode) ? 1 : 0;
        }} else if (errno == EACCES || errno == EPERM) {{
            res = -2;
        }} else if (errno == ENOENT) {{
            res = -1;
        }} else if (errno == ENOTDIR) {{
            res = -14;
        }} else if (errno == ENAMETOOLONG || errno == ELOOP) {{
            res = -13;
        }} else {{
            res = -3;
        }}
        if (buf != stack_buf) free(buf);
        return res;
#endif
    }}
"#
                ));
            }
            "rt_file_size" => {
                dispatch_arms.push_str(&format!(
                    r#"    if (op_id == {idx}) {{
#ifdef _WIN32
        return -3;
#else
        if (argc < 1 || argv[0] == 0) return -1;
        const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
        uint32_t len = *(const uint32_t *)(p + 8);
        if (len == 0 || memchr(p + 16, 0, len) != NULL) return -1;
        if (len >= 4096) return -3;
        char buf[4096];
        memcpy(buf, p + 16, len);
        buf[len] = '\0';
        struct stat st;
        if (stat(buf, &st) == 0) {{
            return st.st_size >= 0 ? (int64_t)st.st_size : -3;
        }}
        if (errno == EACCES || errno == EPERM) return -2;
        if (errno == ENOENT || errno == ENOTDIR || errno == ENAMETOOLONG) return -1;
        return -3;
#endif
    }}
"#
                ));
            }
            "rt_read_file_into" => {
                dispatch_arms.push_str(&format!(
                    r#"    if (op_id == {idx}) {{
#ifdef _WIN32
        return -3;
#else
        if (argc < 3 || argv[0] == 0 || argv[1] == 0) return -1;
        const uint8_t *p = (const uint8_t *)(uintptr_t)argv[0];
        uint32_t plen = *(const uint32_t *)(p + 8);
        if (plen == 0 || memchr(p + 16, 0, plen) != NULL) return -1;
        if (plen >= 4096) return -3;
        char path_buf[4096];
        memcpy(path_buf, p + 16, plen);
        path_buf[plen] = '\0';
        uint8_t *dst = (uint8_t *)(uintptr_t)argv[1];
        uint32_t buf_len = *(const uint32_t *)(dst + 8);
        int64_t max_len = argv[2];
        if (max_len <= 0) return 0;
        if ((uint64_t)max_len > (uint64_t)buf_len) max_len = (int64_t)buf_len;
        if (max_len == 0) return 0;
        int fd = open(path_buf, O_RDONLY);
        if (fd < 0) {{
            if (errno == EACCES || errno == EPERM) return -2;
            if (errno == ENOENT || errno == ENOTDIR || errno == ENAMETOOLONG) return -1;
            return -3;
        }}
        int64_t total = 0;
        while (total < max_len) {{
            ssize_t n = read(fd, dst + 16 + total, (size_t)(max_len - total));
            if (n > 0) {{
                total += (int64_t)n;
            }} else if (n == 0) {{
                break;
            }} else if (errno != EINTR) {{
                int err = errno;
                close(fd);
                if (err == EBADF) return -1;
                if (err == EACCES || err == EPERM) return -2;
                return -3;
            }}
        }}
        close(fd);
        return total;
#endif
    }}
"#
                ));
            }
            // Generated by the frontend, with the op as its name (ADR 0184).
            op if op.starts_with("mimoid_ffi_") => {
                protos.push_str(&format!("extern int64_t {op}(const int64_t *argv);\n"));
                dispatch_arms.push_str(&format!("    if (op_id == {idx}) return {op}(argv);\n"));
            }
            op => {
                if let Some(f) = thread_function(op).filter(|_| has_threads) {
                    dispatch_arms.push_str(&format!("    if (op_id == {idx}) return {f}(argv);\n"));
                } else if op == "rt_thread_delay" {
                    dispatch_arms.push_str(&format!(
                        "    if (op_id == {idx}) {{ t_sleep(argv[0]); return 0; }}\n"
                    ));
                } else if let Some(f) = process_function(op) {
                    needs_handles = true;
                    dispatch_arms.push_str(&format!("    if (op_id == {idx}) return {f}(argv);\n"));
                } else if let Some(f) = path_function(op) {
                    needs_handles = true;
                    needs_paths = true;
                    dispatch_arms.push_str(&format!("    if (op_id == {idx}) return {f}(argv);\n"));
                } else if let Some(n) = system_effect_without_c(op) {
                    dispatch_arms.push_str(&format!("    if (op_id == {idx}) return {n};\n"));
                } else if let Some(f) = handle_function(op) {
                    needs_handles = true;
                    dispatch_arms.push_str(&format!("    if (op_id == {idx}) return {f}(argv);\n"));
                }
            }
        }
    }
    // Other code of the program can leave output in the buffers of C.
    let flushes =
        if *c != CLink::default() || module.host_effects.iter().any(|h| h.op == "rt_putstr") {
            "#define H_FLUSHES 1\n"
        } else {
            "#define H_FLUSHES 0\n"
        };
    let mut parts = String::new();
    for (used, part) in [
        (needs_handles || has_threads, include_str!("failures.c")),
        (sleeps, include_str!("sleep.c")),
        (has_threads, include_str!("threads.c")),
        (needs_handles, include_str!("handles.c")),
        (has_processes, include_str!("processes.c")),
        (needs_paths, include_str!("paths.c")),
    ] {
        if used {
            parts.push('\n');
            parts.push_str(part);
        }
    }
    let threads = if has_threads {
        if safepoints {
            "#include <pthread.h>\n#define H_THREADS 1\n#define H_SAFEPOINTS 1\n"
        } else {
            "#include <pthread.h>\n#define H_THREADS 1\n#define H_SAFEPOINTS 0\n"
        }
    } else {
        "#define H_THREADS 0\n"
    };
    let extra_headers = if needs_handles || needs_fs || sleeps {
        "#include <errno.h>\n#include <fcntl.h>\n#include <stdlib.h>\n#include <string.h>\n#include <sys/stat.h>\n#ifdef _WIN32\n#include <io.h>\n#include <windows.h>\n#else\n#include <poll.h>\n#include <time.h>\n#include <unistd.h>\n#endif\n"
    } else {
        ""
    };
    // The write to a pipe that nobody reads fails, instead of a signal (ADR 0196).
    let (signal_header, ignore_sigpipe) = if module.source_lang.as_deref() == Some("haskell") {
        (
            "#include <signal.h>\n",
            "#ifdef SIGPIPE\n    signal(SIGPIPE, SIG_IGN);\n#endif\n",
        )
    } else {
        ("", "")
    };
    // `posix_spawn_file_actions_addchdir_np` of glibc and musl needs _GNU_SOURCE.
    let (gnu_source, process_headers) = if has_processes {
        (
            "#define _GNU_SOURCE\n",
            "#include <signal.h>\n#include <spawn.h>\n#include <sys/wait.h>\n",
        )
    } else {
        ("", "")
    };
    let path_headers = if needs_paths {
        "#ifndef _WIN32\n#include <dirent.h>\n#include <pwd.h>\n#endif\n"
    } else {
        ""
    };
    let keep_arguments = if needs_handles {
        "    h_argc = argc;\n    h_argv = argv;\n"
    } else {
        "    (void)argc;\n    (void)argv;\n"
    };
    let start = match artifact {
        CArtifact::Exe => format!(
            "extern int64_t {ENTRY}(void);\nint main(int argc, char **argv) {{\n\
             {ignore_sigpipe}{keep_arguments}    \
             __mimoid_set_host_ctx(NULL, (void *)host_dispatch);\n    \
             return (int){ENTRY}();\n}}\n"
        ),
        CArtifact::SharedLib => "__attribute__((constructor)) static void start(void) {\n    \
             __mimoid_set_host_ctx(NULL, (void *)host_dispatch);\n}\n"
            .to_owned(),
    };
    let c_src = format!(
        r#"{gnu_source}#include <stdint.h>
#include <stdio.h>
{signal_header}{extra_headers}{process_headers}{path_headers}
{flushes}{threads}{parts}
extern void __mimoid_set_host_ctx(void *user_data, void *dispatch_fn);
{protos}
static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc, int64_t *out_cost, int64_t *out_err) {{
    (void)ctx;
    (void)op_id;
    (void)argv;
    (void)argc;
    *out_cost = 0;
    *out_err = 0;
{dispatch_arms}    return 0;
}}

{start}"#
    );
    fs::write(&shim_c, c_src).map_err(|e| format!("write shim.c failed: {e}"))?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir out parent failed: {e}"))?;
    }
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let mut cmd = Command::new(&cc);
    cmd.arg("-O2");
    if has_threads {
        // A part of the C library since glibc 2.34.
        cmd.arg("-pthread");
    }
    for dir in &c.include_dirs {
        cmd.arg("-I").arg(dir);
    }
    cmd.arg(&shim_c).args(c.write_sources(&tmp)?).args(&c.files);
    match artifact {
        CArtifact::Exe => {
            cmd.arg(&lib_a);
        }
        CArtifact::SharedLib => {
            cmd.args(["-shared", "-fPIC"]);
            if base.target == TargetTriple::Aarch64AppleDarwin {
                cmd.arg("-Wl,-force_load").arg(&lib_a);
            } else {
                cmd.arg("-Wl,--whole-archive")
                    .arg(&lib_a)
                    .arg("-Wl,--no-whole-archive");
            }
        }
    }
    let status = cmd
        .args(&c.args)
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

/// How a source file was read (ADR 0059).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceEncoding {
    /// The file is valid UTF-8 and was read as it is.
    Utf8,
    /// The file is not valid UTF-8; each byte was read as the Unicode character of the
    /// same number.
    Latin1,
}

/// One input of a frontend (ADR 0059): its path, its text in UTF-8, and how the file was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceText {
    pub path: PathBuf,
    /// The UTF-8 text handed to the parser.
    pub text: String,
    /// How the original file was read.
    pub encoding: SourceEncoding,
}

impl SourceText {
    /// A source that is already UTF-8 text.
    #[must_use]
    pub fn utf8(path: impl Into<PathBuf>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            text: text.into(),
            encoding: SourceEncoding::Utf8,
        }
    }

    /// Read file bytes: valid UTF-8 as it is, anything else as Latin-1, so that one byte
    /// becomes one character and lines and columns match the original bytes.
    #[must_use]
    pub fn from_bytes(path: impl Into<PathBuf>, bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => Self::utf8(path, text),
            Err(e) => Self {
                path: path.into(),
                text: e.into_bytes().into_iter().map(char::from).collect(),
                encoding: SourceEncoding::Latin1,
            },
        }
    }

    /// Read a source file with [`SourceText::from_bytes`].
    pub fn read(path: &Path) -> Result<Self, String> {
        fs::read(path)
            .map(|bytes| Self::from_bytes(path, bytes))
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))
    }
}

/// The warning for a source read as Latin-1 (ADR 0059).
#[must_use]
pub fn latin1_warning(path: &Path) -> String {
    format!("{}: warning: decoded as Latin-1", path.display())
}

/// Inputs that [`compile_program`] accepts: a [`SourceText`], or a `(path, text)` pair of
/// UTF-8 text.
pub trait ToSourceText {
    fn to_source_text(&self) -> SourceText;
}

impl ToSourceText for SourceText {
    fn to_source_text(&self) -> SourceText {
        self.clone()
    }
}

impl<P: AsRef<Path>, S: AsRef<str>> ToSourceText for (P, S) {
    fn to_source_text(&self) -> SourceText {
        SourceText::utf8(self.0.as_ref(), self.1.as_ref())
    }
}

/// The stack of the thread that parses and lowers a program (ADR 0059): lowering recurses
/// in proportion to the depth of the syntax tree.
const COMPILE_STACK_BYTES: usize = 512 * 1024 * 1024;

/// Run `f` on a thread with a [`COMPILE_STACK_BYTES`] stack. `libpeghs` parses, and the
/// compiler lowers, on the stack of the calling thread, so the CLI runs on such a thread too.
pub fn with_compile_stack<T: Send>(
    f: impl FnOnce() -> Result<T, String> + Send,
) -> Result<T, String> {
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    {
        f()
    }
    #[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("mimoid-frontend".to_owned())
            .stack_size(COMPILE_STACK_BYTES)
            .spawn_scoped(scope, f)
            .map_err(|e| format!("failed to start the compiler thread: {e}"))?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// Execute the standard compiler CLI for a `languages/<lang>` binary whose frontend lowers
/// each input on its own: `compile_source(path, source, is_entry)` converts one source file
/// into a `FrontendCoreModule`. Frontends not yet migrated to ADR 0052 use this.
pub fn run_compiler_cli<F, D>(lang: &str, compile_source: F, dump_cst_fn: D) -> !
where
    F: Fn(&Path, &str, bool) -> Result<FrontendCoreModule, String> + Sync,
    D: Fn(&str) -> Result<String, String> + Sync,
{
    let compile_all = |inputs: &[SourceText]| {
        inputs
            .iter()
            .enumerate()
            .map(|(idx, src)| {
                compile_source(&src.path, &src.text, idx == 0)
                    .map_err(|e| with_source_path(&src.path, &e))
            })
            .collect::<Result<Vec<_>, String>>()
    };
    exit_with(
        lang,
        with_compile_stack(|| run_inner(lang, compile_all, &dump_cst_fn)),
    )
}

/// Execute the compiler CLI for a language that compiles all its sources together.
/// `compile_all(sources)` gets every input in order (the first is the entry) and returns
/// the modules to link. Parsing and lowering run on a thread with a large stack (ADR 0059).
pub fn run_program_compiler_cli<G, D>(lang: &str, compile_all: G, dump_cst_fn: D) -> !
where
    G: Fn(&[SourceText]) -> Result<Vec<FrontendCoreModule>, String> + Sync,
    D: Fn(&str) -> Result<String, String> + Sync,
{
    run_program_compiler_cli_with_exports(lang, |s, _exports| compile_all(s), dump_cst_fn)
}

/// Like [`run_program_compiler_cli`], but passes any `--export <symbol>` flags to the compiler.
pub fn run_program_compiler_cli_with_exports<G, D>(lang: &str, compile_all: G, dump_cst_fn: D) -> !
where
    G: Fn(&[SourceText], &[String]) -> Result<Vec<FrontendCoreModule>, String> + Sync,
    D: Fn(&str) -> Result<String, String> + Sync,
{
    let flags = LanguageFlags {
        help: "",
        parse: |(), _| Ok(0),
        set_target: |(), _| (),
    };
    run_program_compiler_cli_with_flags(
        lang,
        &flags,
        |sources, exports, ()| Ok((compile_all(sources, exports)?, CLink::default())),
        |src, ()| dump_cst_fn(src),
    )
}

/// The C that a program needs next to its own code (ADR 0184).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CLink {
    /// Generated translation units: file name and text.
    pub sources: Vec<(String, String)>,
    /// C files of the user, compiled as they are.
    pub files: Vec<PathBuf>,
    /// Directories for `#include`.
    pub include_dirs: Vec<PathBuf>,
    /// Arguments for the C linker.
    pub args: Vec<String>,
    /// Why the program needs C, such as `foreign import c_open`. `None` when it only links
    /// the files of the user.
    pub needed_by: Option<String>,
}

impl CLink {
    fn write_sources(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        self.sources
            .iter()
            .map(|(name, text)| {
                let path = dir.join(name);
                fs::write(&path, text).map_err(|e| format!("write {name} failed: {e}"))?;
                Ok(path)
            })
            .collect()
    }
}

/// The flags that only one language's compiler has (ADR 0189).
pub struct LanguageFlags<O> {
    /// Lines for `--help`, after the usage line.
    pub help: &'static str,
    /// Reads a flag at the start of the arguments into the options, and returns how many
    /// arguments it took: `0` for a flag it does not know.
    pub parse: fn(&mut O, &[String]) -> Result<usize, String>,
    /// Tells the options the target of the output.
    pub set_target: fn(&mut O, TargetTriple),
}

/// Like [`run_program_compiler_cli_with_exports`], with flags of the language's own.
pub fn run_program_compiler_cli_with_flags<O, G, D>(
    lang: &str,
    flags: &LanguageFlags<O>,
    compile_all: G,
    dump_cst_fn: D,
) -> !
where
    O: Default,
    G: Fn(&[SourceText], &[String], &O) -> Result<(Vec<FrontendCoreModule>, CLink), String> + Sync,
    D: Fn(&str, &O) -> Result<String, String> + Sync,
{
    exit_with(
        lang,
        with_compile_stack(|| run_inner_with_flags(lang, flags, &compile_all, &dump_cst_fn)),
    )
}

/// A frontend that resolves names against all inputs (ADR 0052).
#[derive(Clone, Copy)]
pub struct ModuleFrontend {
    /// Parse one source file into its CST.
    pub parse: fn(&SourceText) -> Result<CstNode, String>,
    /// Collect the modules and names one input defines, before any input is lowered.
    pub collect_interface: fn(&SourceText, &CstNode, usize) -> Result<ModuleInterface, String>,
    /// Lower one input: `(source, cst, input_index, is_entry, env)`.
    pub compile_source:
        fn(&SourceText, &CstNode, usize, bool, &NameEnv) -> Result<FrontendCoreModule, String>,
    /// Render the CST of one source file for `--dump-cst`.
    pub dump_cst: fn(&str) -> Result<String, String>,
    /// Add the code no input defines but the lowered inputs use, such as a standard library
    /// compiled from embedded source (Koka, ADR 0058): `(sources, csts, env, lowered inputs)`
    /// to the modules of the whole program, the inputs first and in their order. `None` for
    /// a frontend whose program is its inputs.
    pub compile_library: Option<LibraryHook>,
    /// Infer the types of all inputs before any input is lowered (ADR 0303): `(sources,
    /// csts, env)` to what [`NameEnv::inference`] holds. The CSTs are empty when the driver
    /// does not keep them. `None` for a frontend that does not infer types here.
    pub infer: Option<InferHook>,
}

/// See [`ModuleFrontend::infer`].
pub type InferHook = fn(&[SourceText], &[CstNode], &NameEnv) -> Inference;

/// The names of all inputs, with the types that the inference of `frontend` finds.
fn environment(
    frontend: &ModuleFrontend,
    inputs: &[SourceText],
    csts: &[CstNode],
    interfaces: &[ModuleInterface],
) -> NameEnv {
    let mut env = NameEnv::from_interfaces(interfaces);
    if let Some(infer) = frontend.infer {
        env.inference = Arc::new(infer(inputs, csts, &env));
    }
    env
}

/// See [`ModuleFrontend::compile_library`].
pub type LibraryHook = fn(
    &[SourceText],
    &[CstNode],
    &NameEnv,
    Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String>;

/// Environment variable controlling the maximum number of parallel parse/lower worker
/// threads (ADR 0088).
pub const PARSE_THREADS_ENV: &str = "MIMOID_PARSE_THREADS";

/// Parse `MIMOID_PARSE_THREADS` (ADR 0088): positive integers set the upper bound on
/// worker threads, clamped to `input_len.max(1)`. Unset, zero, negative, or non-numeric
/// values default to `1`.
#[must_use]
pub fn parse_thread_count(value: Option<&str>, input_len: usize) -> usize {
    let requested = value
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n >= 1)
        .unwrap_or(1);
    requested.min(input_len.max(1))
}

fn parse_threads_from_env(input_len: usize) -> usize {
    parse_thread_count(std::env::var(PARSE_THREADS_ENV).ok().as_deref(), input_len)
}

/// Compile a whole program in two phases (ADR 0052): parse every input, collect every
/// interface, merge them into one `NameEnv`, then lower each input against it. The first
/// input is the entry. Errors carry the source path (ADR 0051). Parsing and lowering run on
/// a thread with a large stack, so that deep syntax trees compile (ADR 0059).
///
/// The maximum number of parallel worker threads is controlled by [`PARSE_THREADS_ENV`]
/// (ADR 0088, default `1`).
pub fn compile_program<I: ToSourceText>(
    frontend: &ModuleFrontend,
    inputs: &[I],
) -> Result<Vec<FrontendCoreModule>, String> {
    let max_threads = parse_threads_from_env(inputs.len());
    compile_sources_with_threads(frontend, inputs, max_threads)
}

/// Compile a whole program with an explicit upper bound on parallel worker threads
/// (ADR 0088). Values below `1` fall back to `1`, and the count is clamped to
/// `inputs.len().max(1)`.
pub fn compile_sources_with_threads<I: ToSourceText>(
    frontend: &ModuleFrontend,
    inputs: &[I],
    max_threads: usize,
) -> Result<Vec<FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = inputs.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| compile_sources(frontend, &sources, max_threads))
}

fn parallel_map_inputs<T: Send>(
    inputs: &[SourceText],
    max_threads: usize,
    f: impl Fn(usize, &SourceText) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    let workers = max_threads.max(1).min(inputs.len().max(1));
    if workers <= 1 {
        return inputs
            .iter()
            .enumerate()
            .map(|(idx, src)| f(idx, src).map_err(|e| with_source_path(&src.path, &e)))
            .collect();
    }
    let worker_results: Vec<Vec<(usize, Result<T, String>)>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for w in 0..workers {
            let f_ref = &f;
            let h = std::thread::Builder::new()
                .name(format!("mimoid-parse-{w}"))
                .stack_size(COMPILE_STACK_BYTES)
                .spawn_scoped(scope, move || {
                    (w..inputs.len())
                        .step_by(workers)
                        .map(|idx| {
                            let src = &inputs[idx];
                            let res = f_ref(idx, src).map_err(|e| with_source_path(&src.path, &e));
                            (idx, res)
                        })
                        .collect::<Vec<_>>()
                })
                .map_err(|e| format!("failed to start worker thread: {e}"))?;
            handles.push(h);
        }
        let mut per_worker = Vec::with_capacity(workers);
        for h in handles {
            per_worker.push(
                h.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            );
        }
        Ok::<Vec<Vec<(usize, Result<T, String>)>>, String>(per_worker)
    })?;
    let mut slots: Vec<Option<Result<T, String>>> = (0..inputs.len()).map(|_| None).collect();
    for items in worker_results {
        for (idx, res) in items {
            slots[idx] = Some(res);
        }
    }
    let mut out = Vec::with_capacity(inputs.len());
    for slot in slots {
        let res = slot.ok_or_else(|| "missing worker result".to_owned())?;
        out.push(res?);
    }
    Ok(out)
}

fn compile_sources(
    frontend: &ModuleFrontend,
    inputs: &[SourceText],
    max_threads: usize,
) -> Result<Vec<FrontendCoreModule>, String> {
    if inputs.len() <= 1 {
        let csts = inputs
            .iter()
            .map(|src| (frontend.parse)(src).map_err(|e| with_source_path(&src.path, &e)))
            .collect::<Result<Vec<_>, String>>()?;
        let interfaces = inputs
            .iter()
            .zip(&csts)
            .enumerate()
            .map(|(idx, (src, cst))| {
                (frontend.collect_interface)(src, cst, idx)
                    .map_err(|e| with_source_path(&src.path, &e))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let env = environment(frontend, inputs, &csts, &interfaces);
        let mods = inputs
            .iter()
            .zip(&csts)
            .enumerate()
            .map(|(idx, (src, cst))| {
                (frontend.compile_source)(src, cst, idx, idx == 0, &env)
                    .map_err(|e| with_source_path(&src.path, &e))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let out = match frontend.compile_library {
            Some(hook) => hook(inputs, &csts, &env, mods),
            None => Ok(mods),
        };
        drop(csts);
        return out;
    }

    // Pass 1 (ADR 0073): parse in parallel, collect `ModuleInterface`, and drop `CstNode` immediately.
    let interfaces = parallel_map_inputs(inputs, max_threads, |idx, src| {
        let cst = (frontend.parse)(src)?;
        let iface = (frontend.collect_interface)(src, &cst, idx)?;
        drop(cst);
        Ok(iface)
    })?;
    let env = environment(frontend, inputs, &[], &interfaces);

    // Pass 2 (ADR 0073): parse and lower each input independently in parallel, dropping `CstNode` immediately.
    let mods = parallel_map_inputs(inputs, max_threads, |idx, src| {
        let cst = (frontend.parse)(src)?;
        let m = (frontend.compile_source)(src, &cst, idx, idx == 0, &env)?;
        drop(cst);
        Ok(m)
    })?;

    match frontend.compile_library {
        Some(hook) => hook(inputs, &[], &env, mods),
        None => Ok(mods),
    }
}

/// Execute the standard compiler CLI with the two-phase driver of [`compile_program`].
pub fn run_module_compiler_cli(lang: &str, frontend: &ModuleFrontend) -> ! {
    let compile_all = |inputs: &[SourceText]| compile_program(frontend, inputs);
    exit_with(
        lang,
        with_compile_stack(|| run_inner(lang, compile_all, frontend.dump_cst)),
    )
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
    F: Fn(&[SourceText]) -> Result<Vec<FrontendCoreModule>, String>,
    D: Fn(&str) -> Result<String, String> + Sync,
{
    let flags = LanguageFlags {
        help: "",
        parse: |(), _| Ok(0),
        set_target: |(), _| (),
    };
    run_inner_with_flags(
        lang,
        &flags,
        |s, _, ()| Ok((compile_all(s)?, CLink::default())),
        |src, ()| dump_cst_fn(src),
    )
}

const PROOFS_HELP: &str = "  \
  --proofs <file>                       check the Lean proofs and TLA+ specifications listed in
                                        this file against the program
  --proof-check <changed|full|off>      check what changed since the last success (default),
                                        check everything again, or check nothing and warn
";

const WASM_STACK_HELP: &str = "  \
  --wasm-stack <host|heap>              deep evaluation on Wasm: use the stack of the host
                                        (default), or move suspended frames to the heap
";

fn run_inner_with_flags<O, F, D>(
    lang: &str,
    flags: &LanguageFlags<O>,
    compile_all: F,
    dump_cst_fn: D,
) -> Result<(), String>
where
    O: Default,
    F: Fn(&[SourceText], &[String], &O) -> Result<(Vec<FrontendCoreModule>, CLink), String>,
    D: Fn(&str, &O) -> Result<String, String> + Sync,
{
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!(
            "usage: mimoid-{lang} <main_src> [<dep_src> ...] -o <out> [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib|mcor>] [--export <symbol>] [--dump-cst] [--dump-mcore] [--dump-mssa] [--stats] [--no-opt] [--wasm-stack <host|heap>] [--proofs <file>] [--proof-check <changed|full|off>]"
        );
        eprint!("{WASM_STACK_HELP}{PROOFS_HELP}");
        eprint!("{}", flags.help);
        return if args.is_empty() {
            Err("no input files".to_owned())
        } else {
            Ok(())
        };
    }

    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut out_path: Option<PathBuf> = None;
    let mut exports: Vec<String> = Vec::new();
    let mut target = host_target();
    let mut emit = OutputEmit::Auto;
    let mut optimize = true;
    let mut dump_cst = false;
    let mut dump_mcore = false;
    let mut dump_mssa = false;
    let mut show_stats = false;
    let mut wasm_stack = WasmStackMode::Host;
    let mut proofs: Option<PathBuf> = None;
    let mut proof_mode: Option<ProofMode> = None;
    let mut options = O::default();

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
            "--export" => {
                i += 1;
                let sym = args.get(i).ok_or("missing symbol after --export")?;
                exports.push(sym.clone());
            }
            "--wasm-stack" => {
                i += 1;
                wasm_stack = match args.get(i).map(String::as_str) {
                    Some("host") => WasmStackMode::Host,
                    Some("heap") => WasmStackMode::Heap,
                    Some(other) => return Err(format!("unknown --wasm-stack '{other}'")),
                    None => return Err("missing host or heap after --wasm-stack".to_owned()),
                };
            }
            "--proofs" => {
                i += 1;
                let p = args.get(i).ok_or("missing file after --proofs")?;
                proofs = Some(PathBuf::from(p));
            }
            "--proof-check" => {
                i += 1;
                let mode =
                    (args.get(i)).ok_or("missing changed, full, or off after --proof-check")?;
                let known = ProofMode::from_name(mode);
                proof_mode = Some(known.ok_or(format!("unknown --proof-check '{mode}'"))?);
            }
            "--no-opt" => optimize = false,
            "--dump-cst" => dump_cst = true,
            "--dump-mcore" => dump_mcore = true,
            "--dump-mssa" => dump_mssa = true,
            "--stats" => show_stats = true,
            s if s.starts_with('-') => match (flags.parse)(&mut options, &args[i..])? {
                0 => return Err(format!("unknown flag '{s}'")),
                taken => i += taken - 1,
            },
            p => inputs.push(PathBuf::from(p)),
        }
        i += 1;
    }

    if inputs.is_empty() {
        return Err("missing input source file(s)".to_owned());
    }
    if proof_mode.is_some() && proofs.is_none() {
        return Err("--proof-check needs --proofs <file>".to_owned());
    }
    let proofs = proofs
        .map(|p| ProofList::read(&p))
        .transpose()
        .map_err(|e| e.to_string())?;
    (flags.set_target)(&mut options, target);
    CompileOptions {
        target,
        wasm_stack,
        ..CompileOptions::default()
    }
    .check_wasm_stack()?;

    // Each file is read once, so a Latin-1 file is warned about once (ADR 0059).
    let mut warned: Vec<&Path> = Vec::new();
    let sources = inputs
        .iter()
        .map(|p| {
            let src = SourceText::read(p)?;
            if src.encoding == SourceEncoding::Latin1 && !warned.contains(&p.as_path()) {
                warned.push(p);
                eprintln!("{}", latin1_warning(p));
            }
            Ok(src)
        })
        .collect::<Result<Vec<_>, String>>()?;

    if dump_cst {
        for src in &sources {
            println!("=== CST {} ===", src.path.display());
            print!("{}", dump_cst_fn(&src.text, &options)?);
        }
        if out_path.is_none() {
            return Ok(());
        }
    }

    let out_p = out_path.ok_or("missing required -o <output>")?;

    let (mods, c) = compile_all(&sources, &exports, &options)?;
    let is_wasm = target.as_str().starts_with("wasm32");
    if let (true, Some(decl)) = (is_wasm, &c.needed_by) {
        return Err(format!(
            "{decl}: C functions are not supported for {} (ADR 0184)",
            target.as_str()
        ));
    }

    let mut linked = if mods.len() == 1 {
        mods.into_iter().next().unwrap()
    } else {
        link_frontend_modules(&mods).map_err(|e| format!("module link error: {e}"))?
    };
    let has_threads = match emit {
        OutputEmit::Mcor => true,
        OutputEmit::Auto | OutputEmit::Exe => !is_wasm && !target.as_str().contains("windows"),
        _ => false,
    };
    if !has_threads {
        let sleeps = emit == OutputEmit::Exe && target == TargetTriple::Wasm32Wasip1;
        remove_system_effects(&mut linked, sleeps);
    }
    // From here on only the optimizer changes the program.
    let linked = Arc::new(linked);
    let proofs = match proofs {
        Some(list) => ProofCheck::start(Arc::clone(&linked), list, proof_mode.unwrap_or_default()),
        None => ProofCheck::none(),
    };

    if matches!(
        emit,
        OutputEmit::Mcor | OutputEmit::Obj | OutputEmit::StaticLib
    ) && !c.sources.is_empty()
    {
        proofs.finish()?;
        let mut dir = out_p.clone().into_os_string();
        dir.push(".ffi");
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).map_err(|e| format!("mkdir failed: {e}"))?;
        c.write_sources(&dir)?;
    }

    if emit == OutputEmit::Mcor {
        let bytes = linked.to_binary_bytes();
        proofs.finish()?;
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
        && !dump_mcore
        && !dump_mssa
        && !show_stats
    {
        let options = CompileOptions {
            optimize,
            target,
            ..CompileOptions::default()
        };
        return link_with_c(&linked, &options, &c, CArtifact::Exe, &out_p, &proofs);
    }
    if emit == OutputEmit::SharedLib && c.needed_by.is_some() {
        let options = CompileOptions {
            optimize,
            target,
            ..CompileOptions::default()
        };
        return link_with_c(&linked, &options, &c, CArtifact::SharedLib, &out_p, &proofs);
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
            rt_host_effects: if lang == "haskell"
                && target == TargetTriple::Wasm32Wasip1
                && emit == OutputEmit::Exe
            {
                RtHostEffects::Wasi
            } else {
                RtHostEffects::Import
            },
            wasm_stack,
            ..CompileOptions::default()
        },
    )
    .map_err(|e| format!("mimoid compile error: {e}"))?;
    proofs.finish()?;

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
