//! Root ADR 0196, stage 1: a handle is written to its own file. Expected values are the output
//! of GHC 9.10.3 on the same programs.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, RtHostEffects, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::compile_to_host_native_exe;
use mimoid_lang_common::harness::run_wasm_on_main_thread;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir() -> PathBuf {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mimoid_hs_adr0196_{}_{seq}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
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

fn compile(src: &str) -> FrontendCoreModule {
    let mods = compile_program(&[(Path::new("Main.hs"), src)]).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

fn artifact(module: &FrontendCoreModule, options: CompileOptions) -> Vec<u8> {
    let options = CompileOptions {
        optimize: true,
        ..options
    };
    compile_frontend_core(module, &options)
        .expect("compile")
        .artifact
}

fn run(command: &mut Command, stdin: &[u8]) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let _ = child.stdin.take().expect("stdin").write_all(stdin);
    child.wait_with_output().expect("wait")
}

/// The macOS and Linux executables: linked with the C host functions, and without C.
fn run_native(module: &FrontendCoreModule, stdin: &[u8]) -> Vec<(&'static str, Output)> {
    let dir = temp_dir();
    let linked = dir.join("linked");
    compile_to_host_native_exe(module, native_target(), true, &linked).expect("linked executable");
    let standalone = dir.join("standalone");
    let options = CompileOptions {
        target: native_target(),
        emit: EmitKind::Exe,
        ..CompileOptions::default()
    };
    fs::write(&standalone, artifact(module, options)).expect("write executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&standalone, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let runs = vec![
        ("linked with C", run(&mut Command::new(&linked), stdin)),
        ("without C", run(&mut Command::new(&standalone), stdin)),
    ];
    let _ = fs::remove_dir_all(&dir);
    runs
}

fn wasip1(module: &FrontendCoreModule, rt_host_effects: RtHostEffects) -> Vec<u8> {
    let options = CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        emit: EmitKind::Exe,
        rt_host_effects,
        ..CompileOptions::default()
    };
    artifact(module, options)
}

/// A WASI Preview 1 executable, under the WASI implementation of Node.
fn run_wasi(module: &FrontendCoreModule, stdin: &[u8]) -> Output {
    let dir = temp_dir();
    let wasm = dir.join("main.wasm");
    fs::write(&wasm, wasip1(module, RtHostEffects::Wasi)).expect("write wasm");
    let js = dir.join("run.mjs");
    let runner = "import fs from 'node:fs';\n\
         import { WASI } from 'node:wasi';\n\
         const wasi = new WASI({ version: 'preview1', returnOnExit: true });\n\
         const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));\n\
         process.exitCode = wasi.start(new WebAssembly.Instance(module, wasi.getImportObject()));\n";
    fs::write(&js, runner).expect("write runner");
    let out = run(
        Command::new("node")
            .arg("--no-warnings")
            .arg(&js)
            .arg(&wasm),
        stdin,
    );
    let _ = fs::remove_dir_all(&dir);
    out
}

fn run_everywhere(src: &str) -> Vec<(&'static str, Output)> {
    let module = compile(src);
    let mut runs = run_native(&module, b"");
    runs.push(("wasm32-wasip1", run_wasi(&module, b"")));
    let options = CompileOptions {
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let wasm = artifact(&module, options);
    runs.push(("wasm32", run_wasm_on_main_thread(&wasm, &[])));
    runs
}

fn assert_writes(src: &str, stdout: &str, stderr: &str) {
    for (kind, run) in run_everywhere(src) {
        assert!(run.status.success(), "{kind}: {run:?}\n{src}");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            stdout,
            "{kind}\n{src}"
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stderr),
            stderr,
            "{kind}\n{src}"
        );
    }
}

#[test]
fn adr0196_i1_each_handle_writes_to_its_own_file() {
    let src = r#"module Main where
import qualified Data.ByteString as BS
import Data.ByteString.Builder (hPutBuilder, word8)
import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import System.IO

main :: IO ()
main = do
  hPutStr stderr "e" >> putStr "o"
  hPutStrLn stderr "é" >> hPutStrLn stdout "あ"
  TIO.hPutStrLn stderr (T.pack "te") >> TIO.hPutStr stdout (T.pack "to")
  hPutBuilder stdout (word8 65) >> hPutBuilder stderr (word8 66)
  hPutBuilder stdout mempty
  hPutStr stderr ""
  BS.hPut stderr (BS.pack [67])
  print [stdin, stdout, stderr]
  print (stdout == stdout, stdout == stderr)
"#;
    assert_writes(
        src,
        "oあ\ntoA[{handle: <stdin>},{handle: <stdout>},{handle: <stderr>}]\n(True,False)\n",
        "eé\nte\nBC",
    );
}

#[test]
fn adr0196_i3_mixed_writes_keep_their_order() {
    let src = r#"module Main where
import qualified Data.ByteString as BS
import System.IO

main :: IO ()
main = do
  putStr "a" >> BS.hPut stdout (BS.pack [98]) >> putStr "c"
  hPutStr stdout "d" >> putStrLn "e"
  hPutStr stderr "1" >> BS.hPut stderr (BS.pack [50]) >> hPutStrLn stderr "3"
"#;
    assert_writes(src, "abcde\n", "123\n");
}

#[test]
fn adr0196_i4_output_before_a_failure_is_kept() {
    let line = |body: &str| {
        format!(
            "module Main where\nimport Data.Bits\nimport System.IO\n\nmain :: IO ()\nmain = {body}\n"
        )
    };
    for (body, stdout, stderr) in [
        (r#"putStr "b" >> error "x""#, "b", ""),
        (r#"hPutStr stderr "b" >> error "x""#, "", "b"),
        (r#"putStrLn ("ab" ++ error "x")"#, "", ""),
        (r#"hPutStrLn stderr ("ab" ++ error "x")"#, "", ""),
        // The shift is above 2^32 bits, so it fails without the memory (root ADR 0185).
        (
            r#"putStr "b" >> hPutStr stderr "c" >> print (shiftL (1 :: Integer) 8589934592)"#,
            "b",
            "c",
        ),
    ] {
        for (kind, run) in run_everywhere(&line(body)) {
            assert!(!run.status.success(), "{kind}: {body}: {run:?}");
            let out = String::from_utf8_lossy(&run.stdout);
            assert_eq!(out, stdout, "{kind}: {body}");
            // The report of the failure itself may follow, and never holds "ab".
            let err = String::from_utf8_lossy(&run.stderr);
            assert!(err.starts_with(stderr), "{kind}: {body}: {err}");
            assert!(!err.starts_with("ab"), "{kind}: {body}: {err}");
        }
    }
}

#[test]
fn adr0196_i10_wasip1_runs_main_once() {
    let src = r#"module Main where
import qualified Data.ByteString as BS
import System.IO

main :: IO ()
main = do
  putStrLn "a"
  b <- BS.hGetSome stdin 3
  BS.hPut stdout b
  c <- BS.hGetSome stdin 100
  BS.hPut stderr c
  d <- BS.hGetSome stdin 100
  print (BS.length d)
"#;
    let run = run_wasi(&compile(src), b"xyz12");
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "a\nxyz0\n");
    assert_eq!(String::from_utf8_lossy(&run.stderr), "12");
}

/// Reading a file needs no other host effect, so it also works without C. wasm32-wasip1 has no
/// files.
#[test]
fn adr0196_i11_read_file_with_the_present_host_effects() {
    let dir = temp_dir();
    let mut expected = Vec::new();
    let mut body = String::new();
    for size in [0usize, 1, 70000] {
        let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let path = dir.join(format!("{size}.bin"));
        fs::write(&path, &bytes).expect("write file");
        body.push_str(&format!("  BS.readFile {path:?} >>= BS.hPut stdout\n"));
        expected.extend(bytes);
    }
    let src = format!(
        "module Main where\nimport qualified Data.ByteString as BS\nimport System.IO\n\n\
         main :: IO ()\nmain = do\n{body}"
    );
    let module = compile(&src);
    for (kind, run) in run_native(&module, b"") {
        assert!(run.status.success(), "{kind}: {:?}", run.status);
        assert!(run.stdout == expected, "{kind}: {} bytes", run.stdout.len());
    }
    let _ = fs::remove_dir_all(&dir);
    let no_files = compile(
        r#"module Main where
import Control.Exception (IOException, try)
import qualified Data.ByteString as BS

main :: IO ()
main = do
  r <- try (BS.readFile "/") :: IO (Either IOException BS.ByteString)
  putStr (either (const "none") (const "read") r)
"#,
    );
    let run = run_wasi(&no_files, b"");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "none", "{run:?}");
}

#[test]
fn adr0196_i11_unused_host_effects_are_absent() {
    let has = |wasm: &[u8], name: &str| wasm.windows(name.len()).any(|w| w == name.as_bytes());
    let effects = |module: &FrontendCoreModule| -> Vec<String> {
        module.host_effects.iter().map(|e| e.op.clone()).collect()
    };
    // System.IO is imported, and only `putStrLn` is used. The program writes its uncaught
    // exceptions with rt_hput_bytes (ADR 0190).
    let print_only =
        compile("module Main where\nimport System.IO\n\nmain :: IO ()\nmain = putStrLn \"a\"\n");
    assert_eq!(effects(&print_only), ["rt_putstr", "rt_hput_bytes"]);
    let imported = wasip1(&print_only, RtHostEffects::Import);
    assert!(has(&imported, "golem_host") && has(&imported, "rt_putstr"));
    assert!(!has(&imported, "rt_hget_some_into") && !has(&imported, "fd_read"));
    let provided = wasip1(&print_only, RtHostEffects::Wasi);
    assert!(!has(&provided, "golem_host") && !has(&provided, "fd_read"));

    let to_stderr = compile(
        "module Main where\nimport System.IO\n\nmain :: IO ()\nmain = hPutStrLn stderr \"a\"\n",
    );
    assert_eq!(effects(&to_stderr), ["rt_putstr", "rt_hput_bytes"]);
    let imported = wasip1(&to_stderr, RtHostEffects::Import);
    assert!(has(&imported, "rt_hput_bytes") && !has(&imported, "rt_hget_some_into"));
}
