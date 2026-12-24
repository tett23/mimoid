//! Root ADR 0291: `Debug.Trace`. The expected values are the output of GHC 9.10.3 with `-O0`;
//! `fixtures/trace/ghc.sh` writes them.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::compile_to_host_native_exe;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, run_wasm_on_main_thread};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

macro_rules! fixture {
    ($name:literal) => {
        [
            include_str!(concat!("fixtures/trace/", $name, ".hs")),
            include_str!(concat!("fixtures/trace/", $name, ".out")),
            include_str!(concat!("fixtures/trace/", $name, ".err")),
        ]
    };
}

fn compile(source: &str) -> FrontendCoreModule {
    let mods = compile_program(&[(Path::new("Main.hs"), source)]).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

fn native_target() -> TargetTriple {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

/// An executable at a path of its own.
fn native(module: &FrontendCoreModule, name: &str, optimize: bool) -> PathBuf {
    let file = format!("mimoid_hs_adr0291_{}_{name}_{optimize}", std::process::id());
    let exe = std::env::temp_dir().join(file);
    compile_to_host_native_exe(module, native_target(), optimize, &exe).expect("executable");
    exe
}

fn assert_run(kind: &str, run: &Output, stdout: &str, stderr: &str) {
    assert!(run.status.success(), "{kind}: {run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), stdout, "{kind}");
    assert_eq!(String::from_utf8_lossy(&run.stderr), stderr, "{kind}");
}

/// The bytes of both outputs, natively and on wasm, with and without the optimizations.
fn assert_matches_ghc(name: &str, [source, stdout, stderr]: [&str; 3]) {
    let module = compile(source);
    for optimize in [true, false] {
        let exe = native(&module, name, optimize);
        let run = Command::new(&exe).output().expect("run");
        let _ = std::fs::remove_file(&exe);
        let kind = format!("{name}, optimize: {optimize}");
        assert_run(&format!("native {kind}"), &run, stdout, stderr);
        let options = CompileOptions {
            emit: EmitKind::StaticLib,
            optimize,
            ..CompileOptions::default()
        };
        let wasm = compile_frontend_core(&module, &options).expect("wasm");
        let run = run_wasm_on_main_thread(&wasm.artifact, &[]);
        assert_run(&format!("wasm {kind}"), &run, stdout, stderr);
    }
}

#[test]
fn adr0291_i1_i3_messages_match_ghc() {
    assert_matches_ghc("messages", fixture!("messages"));
}

#[test]
fn adr0291_i2_number_and_order_do_not_depend_on_optimization() {
    assert_matches_ghc("order1", fixture!("order1"));
    assert_matches_ghc("order2", fixture!("order2"));
    assert_matches_ghc("order3", fixture!("order3"));
    // `lazy binds share` of ADR 0223, whose test does not see the standard error.
    assert_matches_ghc("share", fixture!("share"));
}

#[cfg(unix)]
#[test]
fn adr0291_i4_closed_stderr_is_ignored() {
    let [source, stdout, _] = fixture!("messages");
    let exe = native(&compile(source), "closed", true);
    let run = Command::new("sh")
        .args(["-c", "exec \"$0\" 2>&-"])
        .arg(&exe)
        .output()
        .expect("run");
    let _ = std::fs::remove_file(&exe);
    assert_run("closed stderr", &run, stdout, "");
}

#[test]
fn adr0291_i5_events_write_nothing() {
    let [source, stdout, stderr] = fixture!("events");
    assert_eq!(stderr, "");
    assert_matches_ghc("events", [source, stdout, stderr]);
}

#[test]
fn adr0291_a3_names_have_the_types_of_ghc() {
    let [source, stdout, _] = fixture!("names");
    let mods = compile_program(&[(Path::new("Main.hs"), source)]).expect("compile Haskell");
    assert_e2e_wasm_and_native(&mods, stdout);
}
