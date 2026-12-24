//! Root ADR 0234: a library can report runtime failures like an executable.

#[path = "../crates/mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;
#[path = "support/memory_limit.rs"]
mod memory_limit;

use cases::{FailCase, builtin_cases, int, library, overflow_cases, prim, structured_aggregated};
use mimoid::builtins::{BuiltinKind, ValType};
use mimoid::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendExpr, FrontendHostEffect, OriginId, RuntimeOrigin,
};
use mimoid::mcore::CycleMode;
use mimoid::{
    CompileErrorKind, CompileOptions, EmitKind, PrimOp, Purity, ResourceLimits, TargetTriple,
    TrapMode, compile_frontend_core,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const CYCLIC: &str = "mimoid: runtime error 3: cyclic thunk\n";
const CYCLIC_X: &str = "mimoid: Main.x depends on its own value\n";
const OUT_OF_MEMORY: &str = "mimoid: runtime error 4: out of memory\n";

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

/// A module whose `lib_entry` calls the host effect `note`, then fails.
struct Failing {
    name: String,
    module: FrontendCoreModule,
    /// The same program without the host effect.
    quiet: FrontendCoreModule,
    code: i64,
    message: &'static str,
}

/// Declares the builtins of every failure.
fn declaring(mut module: FrontendCoreModule) -> FrontendCoreModule {
    module
        .builtins
        .extend(OTHER_FAILURES.map(|(name, _, _)| FrontendBuiltin {
            name: name.to_owned(),
            arity: 0,
            kind: BuiltinKind::Stub,
        }));
    module
}

/// Declares the host effect `note`, and calls it first.
fn noting(mut module: FrontendCoreModule) -> FrontendCoreModule {
    module.host_effects.push(FrontendHostEffect {
        eff: None,
        op: "note".to_owned(),
        params: vec![ValType::Scalar],
        ret: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: None,
        import_name: None,
        metered: false,
    });
    for f in &mut module.funcs {
        if f.name == "lib_entry" {
            let body = std::mem::replace(&mut f.body, int(0));
            f.body = cases::let_(
                "noted",
                FrontendExpr::HostCall {
                    eff: None,
                    op: "note".to_owned(),
                    args: vec![int(1)],
                },
                body,
            );
        }
    }
    module
}

/// The failures that `builtin_cases` does not have.
const OTHER_FAILURES: [(&str, i64, &str); 4] = [
    (
        "__match_fail",
        7,
        "mimoid: runtime error 7: match failure\n",
    ),
    (
        "__assume_fail",
        8,
        "mimoid: runtime error 8: assumption failed\n",
    ),
    (
        "__invalid_char",
        13,
        "mimoid: runtime error 13: character is not a Unicode scalar value\n",
    ),
    (
        "__unsupported",
        14,
        "mimoid: runtime error 14: unsupported operation\n",
    ),
];

/// `lazy x = x + 1 in x`, which needs its own value.
fn cyclic(cycle_mode: CycleMode) -> FrontendExpr {
    let force = || FrontendExpr::Force(Box::new(cases::var("x")));
    FrontendExpr::LetThunk {
        name: "x".to_owned(),
        cycle_mode,
        value: Box::new(prim(PrimOp::Add, vec![force(), int(1)])),
        body: Box::new(force()),
    }
}

fn failing() -> Vec<Failing> {
    let failing = |name: &str, quiet: FrontendCoreModule, code, message| {
        let quiet = declaring(quiet);
        Failing {
            name: name.to_owned(),
            module: noting(quiet.clone()),
            quiet,
            code,
            message,
        }
    };
    let cycle = |mode| library(vec![cases::entry(cyclic(mode))]);
    let with_origin = FrontendCoreModule {
        origins: vec![RuntimeOrigin {
            cyclic_message: CYCLIC_X.to_owned(),
        }],
        ..cycle(CycleMode::BlackholeAt(OriginId(0)))
    };
    let from_case =
        |case: FailCase| failing(&case.name, library(case.funcs), case.code, case.message);
    builtin_cases()
        .into_iter()
        .chain(overflow_cases())
        .map(from_case)
        .chain(OTHER_FAILURES.map(|(name, code, message)| {
            let funcs = cases::guarded_failure(name, 1);
            failing(name, library(funcs), code, message)
        }))
        .chain([
            failing("cyclic", cycle(CycleMode::Blackhole), 3, CYCLIC),
            failing("cyclic_origin", with_origin, 3, CYCLIC_X),
        ])
        .collect()
}

/// `lib_entry` that asks for `2^50` bytes, more than any address space has.
fn out_of_memory() -> FrontendCoreModule {
    let array = prim(PrimOp::ArrayNew, vec![int(1 << 47), int(0)]);
    noting(library(vec![cases::entry(cases::let_(
        "a",
        array,
        prim(PrimOp::ArrayGet, vec![cases::var("a"), int(0)]),
    ))]))
}

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    compile_frontend_core(module, opts)
        .unwrap_or_else(|e| panic!("compile {opts:?}: {e:?}"))
        .artifact
}

fn opts(emit: EmitKind, limits: ResourceLimits, exits: bool) -> Option<CompileOptions> {
    host_target().map(|target| CompileOptions {
        target,
        emit,
        limits,
        exit_on_runtime_failure: exits,
        ..CompileOptions::default()
    })
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0234_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Calls `lib_entry` once, with a sleeping thread beside it when an argument is given.
const HARNESS: &str = r#"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>
extern int64_t lib_entry(void);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_set_host_ctx(void *user_data, void *dispatch_fn);
static int64_t host(void *ctx, int64_t op, const int64_t *argv, int64_t argc, int64_t *cost, int64_t *err) {
    printf("a\n");
    fflush(stdout);
    return 0;
}
static void *sleeper(void *arg) {
    for (;;) sleep(60);
    return arg;
}
int main(int argc, char **argv) {
    pthread_t thread;
    if (argc > 1 && pthread_create(&thread, NULL, sleeper, NULL) != 0) return 1;
    __mimoid_set_host_ctx(NULL, (void *)host);
    int64_t r = lib_entry();
    printf("%lld %lld\n", (long long)r, (long long)__mimoid_last_error());
    return 0;
}
"#;

/// An object shows only its own functions to C.
const OBJ_HARNESS: &str = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t lib_entry(void);
int main(void) {
    printf("a\n");
    fflush(stdout);
    return lib_entry() != 0;
}
"#;

/// Links `lib` with the harness. `cc` writes the executable, so it is never busy.
fn link(dir: &Path, lib: &[u8], emit: EmitKind) -> PathBuf {
    let (name, harness) = if emit == EmitKind::Obj {
        ("lib.o", OBJ_HARNESS)
    } else {
        ("lib.a", HARNESS)
    };
    fs::write(dir.join(name), lib).expect("write library");
    fs::write(dir.join("main.c"), harness).expect("write harness");
    let exe = dir.join("main");
    let out = Command::new("cc")
        .arg("-pthread")
        .arg(dir.join("main.c"))
        .arg(dir.join(name))
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run cc");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

fn output_within_10_seconds(cmd: &mut Command, what: &str) -> Output {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the program");
    let start = Instant::now();
    while child.try_wait().expect("poll the program").is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{what}: did not finish within 10 seconds");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().expect("collect output")
}

fn run(module: &FrontendCoreModule, opts: &CompileOptions, args: &[&str], what: &str) -> Output {
    let dir = temp_dir();
    let exe = link(&dir, &compile(module, opts), opts.emit);
    let out = output_within_10_seconds(memory_limit::command(exe, 1024).args(args), what);
    let _ = fs::remove_dir_all(&dir);
    out
}

fn assert_exits_70(out: &Output, message: &str, what: &str) {
    assert_eq!(out.status.code(), Some(70), "{what}: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), message, "{what}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a\n", "{what}");
}

#[test]
fn adr0234_i1_failures_exit_70() {
    for case in failing() {
        for (emit, limits) in [
            (EmitKind::StaticLib, ResourceLimits::default()),
            (EmitKind::StaticLib, structured_aggregated()),
            (EmitKind::Obj, ResourceLimits::default()),
        ] {
            let Some(opts) = opts(emit, limits, true) else {
                return;
            };
            let what = format!("{} {emit:?} {limits:?}", case.name);
            let module = if emit == EmitKind::Obj {
                &case.quiet
            } else {
                &case.module
            };
            let out = run(module, &opts, &[], &what);
            assert_exits_70(&out, case.message, &what);
        }
    }
}

#[test]
fn adr0234_i1_running_out_of_memory_exits_70() {
    let Some(opts) = opts(EmitKind::StaticLib, ResourceLimits::default(), true) else {
        return;
    };
    let out = run(&out_of_memory(), &opts, &[], "out of memory");
    assert_exits_70(&out, OUT_OF_MEMORY, "out of memory");
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn adr0234_i3_library_default_unchanged() {
    for case in failing() {
        for (limits, returns) in [
            (ResourceLimits::default(), false),
            (structured_aggregated(), true),
        ] {
            let Some(opts) = opts(EmitKind::StaticLib, limits, false) else {
                return;
            };
            let what = format!("{} {limits:?}", case.name);
            assert!(
                !contains(&compile(&case.module, &opts), "__mimoid_runtime_fail"),
                "{what}"
            );
            let out = run(&case.module, &opts, &[], &what);
            assert!(out.stderr.is_empty(), "{what}: {out:?}");
            if returns {
                let stdout = String::from_utf8_lossy(&out.stdout);
                assert!(out.status.success(), "{what}: {out:?}");
                assert!(
                    stdout.starts_with("a\n") && stdout.ends_with(&format!(" {}\n", case.code)),
                    "{what}: {stdout}"
                );
            } else {
                assert_eq!(out.status.code(), None, "{what}: {out:?}");
                assert_eq!(String::from_utf8_lossy(&out.stdout), "a\n", "{what}");
            }
        }
    }
}

#[test]
fn adr0234_i6_exits_with_other_threads() {
    let Some(opts) = opts(EmitKind::StaticLib, ResourceLimits::default(), true) else {
        return;
    };
    for case in failing() {
        let out = run(&case.module, &opts, &["thread"], &case.name);
        assert_exits_70(&out, case.message, &case.name);
    }
}

#[test]
fn adr0234_a1_rejects_unsupported_outputs() {
    use TargetTriple::*;
    let module = library(vec![cases::entry(int(1))]);
    let natives = [
        Aarch64AppleDarwin,
        Aarch64UnknownLinuxGnu,
        X86_64UnknownLinuxGnu,
        X86_64UnknownLinuxMusl,
    ];
    let windows = [X86_64PcWindowsGnu, X86_64PcWindowsMsvc];
    let wasm = [Wasm32UnknownUnknown, Wasm32Wasip1];
    let compile = |target, emit| {
        compile_frontend_core(
            &module,
            &CompileOptions {
                target,
                emit,
                limits: ResourceLimits {
                    trap_mode: TrapMode::StructuredError,
                    ..ResourceLimits::default()
                },
                exit_on_runtime_failure: true,
                ..CompileOptions::default()
            },
        )
    };
    let shared = natives.map(|t| (t, EmitKind::SharedLib));
    let libraries = windows
        .into_iter()
        .chain(wasm)
        .flat_map(|t| [EmitKind::Obj, EmitKind::StaticLib, EmitKind::SharedLib].map(|e| (t, e)));
    let executables = wasm.map(|t| (t, EmitKind::Exe));
    for (target, emit) in shared.into_iter().chain(libraries).chain(executables) {
        let err = compile(target, emit).expect_err("must be rejected");
        assert_eq!(err.kind, CompileErrorKind::Validation, "{err:?}");
        assert!(err.message.contains("exit_on_runtime_failure"), "{err:?}");
    }
    for target in natives {
        for emit in [EmitKind::Obj, EmitKind::StaticLib] {
            compile(target, emit).unwrap_or_else(|e| panic!("{target:?} {emit:?}: {e:?}"));
        }
    }
}
