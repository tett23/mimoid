//! A monotonic clock returns successive readings on both supported hosts.
use mimoid::{
    CompileOptions, EmitKind, RtHostEffects, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::{SourceText, host_target};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::{fs, process::Command};

#[test]
fn monotonic_clock_preserves_order() {
    let source = r#"
module Main where
import GHC.Clock
main :: IO ()
main = do
  a <- getMonotonicTimeNSec
  b <- getMonotonicTimeNSec
  c <- getMonotonicTime
  print (a > 0 && a <= b)
  print (c >= 0)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap();
    let expected = b"True\nTrue\n";
    assert_e2e_wasm_and_native(&modules, "True\nTrue\n");

    let module = link_frontend_modules(&modules).expect("link");
    let dir = std::env::temp_dir().join(format!("mimoid-hs-clock-{}", std::process::id()));
    fs::create_dir(&dir).expect("create clock test directory");
    let wasm = compile_frontend_core(
        &module,
        &CompileOptions {
            target: TargetTriple::Wasm32Wasip1,
            emit: EmitKind::Exe,
            rt_host_effects: RtHostEffects::Wasi,
            ..Default::default()
        },
    )
    .expect("compile WASI clock");
    let wasm_path = dir.join("clock.wasm");
    fs::write(&wasm_path, wasm.artifact).expect("write WASI executable");
    let output = Command::new("node")
        .args([
            "--no-warnings",
            "-e",
            r#"
const { WASI } = require('node:wasi');
const fs = require('node:fs');
const wasi = new WASI({version: 'preview1'});
const wasm = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
wasi.start(new WebAssembly.Instance(wasm, {wasi_snapshot_preview1: wasi.wasiImport}));
"#,
        ])
        .arg(&wasm_path)
        .output()
        .expect("run WASI clock");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let native = compile_frontend_core(
            &module,
            &CompileOptions {
                target: host_target(),
                emit: EmitKind::Exe,
                ..Default::default()
            },
        )
        .expect("compile direct native clock");
        let path = dir.join("clock");
        fs::write(&path, native.artifact).expect("write native executable");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("chmod executable");
        let output = Command::new(path)
            .output()
            .expect("run direct native clock");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected);
    }
    fs::remove_dir_all(dir).expect("remove clock test outputs");
}

#[test]
fn unused_clock_does_not_require_host_effect() {
    let source = "module Main where\nimport GHC.Clock\nmain = print True\n";
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert!(
        modules
            .iter()
            .flat_map(|module| &module.host_effects)
            .all(|effect| effect.op != "rt_monotonic_now")
    );
}
