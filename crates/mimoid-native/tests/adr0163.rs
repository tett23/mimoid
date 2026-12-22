//! ADR 0163: `__match_fail` and `__assume_fail` stop native executables with status 70 and a
//! fixed message on fd 2; metered `StructuredError` libraries return `0` and set the error.

use mimoid_ir::builtins::{BuiltinKind, ValType};
use mimoid_ir::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION, lower_frontend_core,
};
use mimoid_ir::mcore::{OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaProgram, analyze_local_allocs,
    lower_to_ssa_profiled_with_worklist_and_simd, lower_trampolines,
};
use mimoid_ir::{
    AbiManifest, CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple, TrapMode,
};
use mimoid_native::emit_native_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const MATCH_MSG: &str = "mimoid: runtime error 7: match failure\n";
const ASSUME_MSG: &str = "mimoid: runtime error 8: assumption failed\n";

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

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn app(f: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: f.to_owned(),
        args,
        is_tail: true,
    }
}

fn builtin(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::BuiltinCall {
        name: name.to_owned(),
        args,
    }
}

fn func(name: &str, is_pub: bool, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn list_ctors() -> Vec<FrontendCtor> {
    vec![
        FrontendCtor {
            name: "Nil".to_owned(),
            tag: 0,
            arity: 0,
            field_names: Vec::new(),
            field_types: Vec::new(),
        },
        FrontendCtor {
            name: "Cons".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["head".to_owned(), "tail".to_owned()],
            field_types: vec![ValType::Unknown, ValType::HeapPtr],
        },
    ]
}

fn module(builtins: &[(&str, usize)], funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: list_ctors(),
        builtins: builtins
            .iter()
            .map(|(n, a)| FrontendBuiltin {
                name: (*n).to_owned(),
                arity: *a,
                kind: BuiltinKind::Stub,
            })
            .collect(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

/// `g x = if x > 0 then 1 else <fail>` and `<entry> = g <x>`.
fn guarded_module(fail: &str, entry: &str, x: i64) -> FrontendCoreModule {
    module(
        &[(fail, 0)],
        vec![
            func(
                "g",
                false,
                &["x"],
                FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Gt,
                        args: vec![var("x"), int(0)],
                    }),
                    then_br: Box::new(int(1)),
                    else_br: Box::new(builtin(fail, Vec::new())),
                },
            ),
            func(entry, true, &[], app("g", vec![int(x)])),
        ],
    )
}

fn const_module(n: i64) -> FrontendCoreModule {
    module(&[], vec![func("main", true, &[], int(n))])
}

/// `main = List.length [1, 2, 4]`.
fn length_module() -> FrontendCoreModule {
    let cons = |h: i64, t: FrontendExpr| FrontendExpr::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![int(h), t],
    };
    let nil = FrontendExpr::MakeCon {
        tag: 0,
        ctor_name: "Nil".to_owned(),
        fields: Vec::new(),
    };
    module(
        &[("List.length", 1)],
        vec![func(
            "main",
            true,
            &[],
            builtin("List.length", vec![cons(1, cons(2, cons(4, nil)))]),
        )],
    )
}

fn lower(module: &FrontendCoreModule, opts: &CompileOptions) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let effective_opt = opts.optimize && opts.limits.metering != MeteringMode::Exact;
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, effective_opt, None);
    let mut ssa = lower_to_ssa_profiled_with_worklist_and_simd(
        &core,
        effective_opt,
        &mut stats,
        None,
        opts.limits.metering == MeteringMode::Disabled,
        None,
    )
    .expect("lower to SSA");
    lower_trampolines(
        &mut ssa,
        opts.target,
        opts.tail_call_mode,
        opts.limits.metering != MeteringMode::Disabled,
        &mut stats,
    );
    if effective_opt {
        analyze_local_allocs(&mut ssa, &mut stats);
    }
    ssa
}

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_native_with_options(&ssa, opts, &abi).expect("emit native")
}

fn exe_opts(target: TargetTriple, limits: ResourceLimits, optimize: bool) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::Exe,
        limits,
        optimize,
        ..CompileOptions::default()
    }
}

fn structured_aggregated() -> ResourceLimits {
    ResourceLimits {
        trap_mode: TrapMode::StructuredError,
        metering: MeteringMode::Aggregated,
        ..ResourceLimits::default()
    }
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0163_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_synced(path: &Path, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .expect("create file");
    file.write_all(bytes).expect("write file");
    file.sync_all().expect("sync file");
}

/// Runs `cmd` with a 10-second limit and returns its output.
fn run_with_timeout(mut cmd: Command, what: &str) -> Output {
    let mut child = loop {
        match cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
            Ok(c) => break c,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => panic!("spawn {what}: {err:?}"),
        }
    };
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("collect output");
            panic!(
                "{what} did not finish within 10 seconds\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn run_exe(bytes: &[u8], tag: &str) -> Output {
    let dir = make_temp_dir(tag);
    let exe = dir.join("prog");
    write_synced(&exe, bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let out = run_with_timeout(Command::new(&exe), tag);
    let _ = fs::remove_dir_all(&dir);
    out
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

#[test]
fn adr0163_i3_match_and_assume_fail_exe_exits_70() {
    let Some(target) = host_target() else {
        return;
    };
    let cases = [
        (
            "match",
            "__match_fail",
            ResourceLimits::default(),
            MATCH_MSG,
        ),
        (
            "match_structured_aggregated",
            "__match_fail",
            structured_aggregated(),
            MATCH_MSG,
        ),
        (
            "assume",
            "__assume_fail",
            ResourceLimits::default(),
            ASSUME_MSG,
        ),
    ];
    for (tag, fail, limits, msg) in cases {
        for optimize in [true, false] {
            let m = guarded_module(fail, "main", 0);
            let out = run_exe(&compile(&m, &exe_opts(target, limits, optimize)), tag);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(70),
                "{tag} opt={optimize}: {out:?}\nstderr: {stderr}"
            );
            assert_eq!(count(&stderr, msg), 1, "{tag} opt={optimize}: {stderr:?}");
            assert!(out.stdout.is_empty(), "{tag} opt={optimize}: {out:?}");
        }
    }
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn compile_and_run_c(lib: &[u8], c_src: &str, tag: &str) -> Output {
    let dir = make_temp_dir(tag);
    let lib_path = dir.join("libprog.a");
    let c_path = dir.join("harness.c");
    let exe_path = dir.join("harness");
    write_synced(&lib_path, lib);
    write_synced(&c_path, c_src.as_bytes());
    let cc = find_tool("cc")
        .or_else(|| find_tool("clang"))
        .or_else(|| find_tool("gcc"))
        .expect("no C compiler (cc/clang/gcc) found");
    let cc_out = Command::new(cc)
        .arg("-O2")
        .arg("-pthread")
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke C compiler");
    assert!(
        cc_out.status.success(),
        "C compile/link failed ({tag}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );
    let out = run_with_timeout(Command::new(&exe_path), tag);
    let _ = fs::remove_dir_all(&dir);
    out
}

#[test]
fn adr0163_i4_library_failure_sets_last_error() {
    let Some(target) = host_target() else {
        return;
    };
    for (fail, code) in [("__match_fail", 7), ("__assume_fail", 8)] {
        let m = guarded_module(fail, "fail_entry", 0);
        let opts = CompileOptions {
            target,
            emit: EmitKind::StaticLib,
            concurrency: ConcurrencyMode::SingleThread,
            limits: structured_aggregated(),
            ..CompileOptions::default()
        };
        let lib = compile(&m, &opts);
        let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t fail_entry(void);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
int main(void) {
    __mimoid_set_limits(1000000, 0, 0);
    int64_t r = fail_entry();
    printf("%lld %lld\n", (long long)r, (long long)__mimoid_last_error());
    return 0;
}
"#;
        let out = compile_and_run_c(&lib, c_src, "lib");
        assert!(out.status.success(), "{fail}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("0 {code}\n"),
            "{fail}"
        );
        assert!(out.stderr.is_empty(), "{fail}: {out:?}");
    }
}

#[test]
fn adr0163_i5_i6_untaken_failure_and_known_builtins_unchanged() {
    let Some(target) = host_target() else {
        return;
    };
    for optimize in [true, false] {
        for limits in [ResourceLimits::default(), structured_aggregated()] {
            let opts = exe_opts(target, limits, optimize);
            let one = run_exe(&compile(&const_module(1), &opts), "one");
            assert_eq!(one.status.code(), Some(0), "{one:?}");
            for fail in ["__match_fail", "__assume_fail"] {
                let out = run_exe(&compile(&guarded_module(fail, "main", 5), &opts), fail);
                assert_eq!(out.status.code(), Some(0), "{fail} opt={optimize}: {out:?}");
                assert!(out.stderr.is_empty(), "{fail} opt={optimize}: {out:?}");
                assert_eq!(out.stdout, one.stdout, "{fail} opt={optimize}");
            }

            let forty_two = run_exe(&compile(&const_module(42), &opts), "const");
            assert_eq!(forty_two.status.code(), Some(0), "{forty_two:?}");
            assert!(forty_two.stderr.is_empty(), "{forty_two:?}");
            assert!(!forty_two.stdout.is_empty(), "{forty_two:?}");

            let three = run_exe(&compile(&const_module(3), &opts), "three");
            let len = run_exe(&compile(&length_module(), &opts), "length");
            assert_eq!(len.status.code(), Some(0), "opt={optimize}: {len:?}");
            assert!(len.stderr.is_empty(), "opt={optimize}: {len:?}");
            assert_eq!(len.stdout, three.stdout, "opt={optimize}");
        }
    }
}
