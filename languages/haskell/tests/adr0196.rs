//! Root ADR 0196: a handle is written to its own file, and a failure is an exception. Expected
//! values are the output of GHC 9.10.3 on the same programs.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, RtHostEffects, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::compile_to_host_native_exe;
use mimoid_lang_common::harness::run_wasm_on_main_thread;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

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

/// Waits for a program. A program that does not end in a minute is killed.
fn wait_within_a_minute(child: &mut Child) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            return status;
        }
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().expect("kill");
            child.wait().expect("wait");
            panic!("the program did not end");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs a program with `stdin` as its input.
fn run(command: &mut Command, stdin: &[u8]) -> Output {
    fn read_all(mut pipe: impl Read) -> Vec<u8> {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).expect("read output");
        bytes
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let mut input = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");
    std::thread::scope(|scope| {
        // A program that ends before it reads its input closes the pipe.
        scope.spawn(move || input.write_all(stdin));
        let stdout = scope.spawn(|| read_all(stdout));
        let stderr = scope.spawn(|| read_all(stderr));
        let status = wait_within_a_minute(&mut child);
        Output {
            status,
            stdout: stdout.join().expect("read stdout"),
            stderr: stderr.join().expect("read stderr"),
        }
    })
}

/// An executable that is linked with the C host functions, in a directory of its own.
struct Linked {
    dir: PathBuf,
    exe: PathBuf,
}

impl Linked {
    fn new(src: &str) -> Self {
        let dir = temp_dir();
        let exe = dir.join("main");
        compile_to_host_native_exe(&compile(src), native_target(), true, &exe).expect("link");
        let work = dir.join("work");
        fs::create_dir_all(&work).expect("work dir");
        Self { dir: work, exe }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.exe);
        command.current_dir(&self.dir);
        command
    }
}

impl Drop for Linked {
    fn drop(&mut self) {
        if let Some(dir) = self.exe.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

fn assert_output(kind: &str, run: &Output, code: i32, stdout: &str, stderr: &[u8]) {
    assert_eq!(run.status.code(), Some(code), "{kind}: {run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), stdout, "{kind}");
    let shown = String::from_utf8_lossy(&run.stderr);
    assert!(run.stderr == stderr, "{kind}: standard error: {shown:?}");
}

/// Runs a program of `files_*.hs` in an empty directory.
fn run_files(body: &str) -> Output {
    let linked = Linked::new(&format!(
        "{}{body}",
        include_str!("adr0196/files_header.hs")
    ));
    let locked = linked.dir.join("locked");
    fs::write(&locked, "").expect("write locked");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o0)).expect("chmod");
    }
    run(&mut linked.command(), b"")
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
    run_wasi_with(module, stdin, &[], &[])
}

fn run_wasi_with(
    module: &FrontendCoreModule,
    stdin: &[u8],
    args: &[&str],
    env: &[(&str, &str)],
) -> Output {
    let dir = temp_dir();
    let wasm = dir.join("main.wasm");
    fs::write(&wasm, wasip1(module, RtHostEffects::Wasi)).expect("write wasm");
    let js = dir.join("run.mjs");
    let runner = "import fs from 'node:fs';\n\
         import { WASI } from 'node:wasi';\n\
         const wasi = new WASI({ version: 'preview1', returnOnExit: true, args: process.argv.slice(2), env: process.env });\n\
         const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));\n\
         process.exitCode = wasi.start(new WebAssembly.Instance(module, wasi.getImportObject()));\n";
    fs::write(&js, runner).expect("write runner");
    let out = run(
        Command::new("node")
            .arg("--no-warnings")
            .arg(&js)
            .arg(&wasm)
            .args(args)
            .envs(env.iter().copied()),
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
    assert_eq!(effects(&print_only), ["rt_hput_bytes"]);
    let imported = wasip1(&print_only, RtHostEffects::Import);
    assert!(has(&imported, "golem_host") && has(&imported, "rt_hput_bytes"));
    assert!(!has(&imported, "rt_putstr") && !has(&imported, "fd_read"));
    let provided = wasip1(&print_only, RtHostEffects::Wasi);
    assert!(!has(&provided, "golem_host") && !has(&provided, "fd_read"));

    let to_stderr = compile(
        "module Main where\nimport System.IO\n\nmain :: IO ()\nmain = hPutStrLn stderr \"a\"\n",
    );
    assert_eq!(effects(&to_stderr), ["rt_hput_bytes"]);
    let imported = wasip1(&to_stderr, RtHostEffects::Import);
    assert!(has(&imported, "rt_hput_bytes") && !has(&imported, "rt_hget_some_into"));

    // Without a function that opens, closes or changes a handle, no other effect is needed.
    assert_eq!(effects(&compile(STANDARD)), ["rt_hput_bytes"]);
    let reads = compile(
        "module Main where\nimport System.IO\n\nmain :: IO ()\nmain = hSetBinaryMode stdin True >> hGetContents' stdin >>= putStr\n",
    );
    assert_eq!(
        effects(&reads),
        [
            "rt_hget_some_into",
            "rt_hput_bytes",
            "rt_hclose",
            "rt_handle_encoding",
            "rt_handle_set_encoding",
        ]
    );
}

#[test]
fn adr0196_i11_an_executable_without_c_names_what_it_lacks() {
    for (main, name) in [
        ("writeFile \"a\" \"b\"", "writeFile"),
        ("hWaitForInput stdin 0 >>= print", "hWaitForInput"),
        ("getArgs >>= print", "getArgs"),
        ("hSetEncoding stdout utf8", "hSetEncoding"),
    ] {
        let module = compile(&format!(
            "module Main where\nimport System.Environment\nimport System.IO\n\nmain :: IO ()\nmain = {main}\n"
        ));
        let options = CompileOptions {
            target: native_target(),
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        };
        let error = compile_frontend_core(&module, &options).expect_err("refused");
        assert!(error.to_string().contains(name), "{main}: {error}");
    }
}

const STANDARD: &str = include_str!("adr0196/standard.hs");

#[test]
fn adr0196_i2_writes_finish_or_throw() {
    let expected = "empty: ok
write to stdin: illegal operation <stdin>
write nothing to stdin: illegal operation <stdin>
bytes to stdin: illegal operation <stdin>
text to stdin: illegal operation <stdin>
flush: ok
flush stdin: illegal operation <stdin>
buffering: ok
asurrogate: invalid argument <stdout>
bsurrogate in a line: invalid argument <stdout>
c\u{10FFFF}doutside: ok
\u{3042}\u{1F600} \u{E9}
text: ok
";
    for (kind, run) in run_everywhere(STANDARD) {
        assert_output(kind, &run, 0, expected, b"");
    }
}

/// GHC writes the standard output when the program ends, and throws nothing.
#[cfg(unix)]
#[test]
fn adr0196_i2_a_closed_standard_output_throws() {
    let linked = Linked::new(
        r#"module Main where
import Control.Exception (IOException, try)
import System.IO

main :: IO ()
main = do
  r <- try (putStrLn "a") :: IO (Either IOException ())
  hPutStr stderr (either (const "exception") (const "ok") r)
  writeFile "a.txt" "b"
  _ <- try (putStrLn "a") :: IO (Either IOException ())
  w <- openFile "b.txt" WriteMode
  _ <- try (putStrLn "a") :: IO (Either IOException ())
  hPutStr w "c" >> hClose w
  readFile "b.txt" >>= hPutStr stderr
"#,
    );
    let mut command = Command::new("sh");
    command
        .args(["-c", "exec \"$0\" >&-"])
        .arg(&linked.exe)
        .current_dir(&linked.dir);
    let run = run(&mut command, b"");
    assert_output("closed output", &run, 0, "", b"exceptionc");
}

#[cfg(unix)]
#[test]
fn adr0196_i2_a_reader_that_ends_first_is_no_failure() {
    let linked = Linked::new("module Main where\nmain :: IO ()\nmain = putStr (cycle \"a\")\n");
    let mut child = linked
        .command()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let mut stdout = child.stdout.take().expect("stdout");
    let (first, status) = std::thread::scope(|scope| {
        let first = scope.spawn(move || {
            let mut first = vec![0; 1 << 20];
            stdout.read_exact(&mut first).map(|()| first)
        });
        let status = wait_within_a_minute(&mut child);
        (first.join().expect("read").expect("read"), status)
    });
    let mut stderr = String::new();
    let mut pipe = child.stderr.take().expect("stderr");
    pipe.read_to_string(&mut stderr).expect("read");
    assert!(first.iter().all(|b| *b == b'a'));
    assert_eq!((status.code(), stderr.as_str()), (Some(0), ""));
}

#[test]
fn adr0196_i5_encodings_do_not_replace_characters() {
    let expected = "read stdout: illegal operation <stdout>
not a byte: invalid argument <stderr>
unknown encoding: does not exist mkTextEncoding
(True,\"xy\")
\"z\\56575\"
wait after the end: illegal operation <stdin>
read a closed handle: illegal operation <stdin>
write to a closed handle: illegal operation <stderr>
flush a closed handle: illegal operation <stderr>
";
    let src = include_str!("adr0196/closing.hs");
    let (stdin, stderr) = (b"xyz\xFF", b"\xFFx\xFFA\xC3\xBF");
    let linked = Linked::new(src);
    let native = run(&mut linked.command(), stdin);
    assert_output("linked with C", &native, 0, expected, stderr);
    let wasi = run_wasi(&compile(src), stdin);
    assert_output("wasm32-wasip1", &wasi, 0, expected, stderr);
}

#[test]
fn adr0196_i5_files_are_text_in_utf8() {
    let expected = r#"one
あtwo
é!
invalid bytes: invalid argument b.bin
invalid bytes of a handle: invalid argument b.bin
"a\56575b"
"a\255b"
"a\255b"
cut: invalid argument cut.txt
"#;
    let run = run_files(include_str!("adr0196/files_text.hs"));
    assert_output("linked with C", &run, 0, expected, b"");
}

#[test]
fn adr0196_i6_closed_and_wrong_way_handles_throw() {
    let expected = r#"{handle: a.txt}
write to a reader: illegal operation a.txt
read a closed file: illegal operation a.txt
read a writer: illegal operation w.txt
open again to read: resource busy w.txt
open again to write: resource busy w.txt
write to a closed file: illegal operation w.txt
kept
write to a file that is read: resource busy w.txt
"ke"
"#;
    let run = run_files(include_str!("adr0196/files_handles.hs"));
    assert_output("linked with C", &run, 0, expected, b"");
}

#[test]
fn adr0196_i7_with_file_closes_once() {
    let run = run_files(include_str!("adr0196/files_exceptions.hs"));
    let expected = "\"stopped\"\nopen after an exception: ok\npartial\n";
    assert_output("linked with C", &run, 0, expected, b"");
}

#[test]
fn adr0196_i8_failures_have_ghc_kinds() {
    let run = run_files(include_str!("adr0196/files_failures.hs"));
    let mut expected = "missing: does not exist missing
missing directory: does not exist missing/x
empty name: does not exist \ndirectory to read: inappropriate type .
directory to write: inappropriate type .
file as a directory: inappropriate type a.txt/x
locked: permission denied locked
exception
missing bytes: does not exist missing
"
    .to_owned();
    // An administrator can open every file.
    if String::from_utf8_lossy(&run.stdout).contains("locked: ok") && is_administrator() {
        eprintln!("skipped: the file without permissions, because the user is an administrator");
        expected = expected.replace("permission denied locked", "ok");
    }
    assert_output("linked with C", &run, 0, &expected, b"");

    // wasm32-wasip1 has no `.` preopen here and no write modes (ADR 0382).
    let src = format!(
        "{}  report \"open\" (openAndClose ReadMode \"a.txt\")\n  report \"write\" (writeFile \"a.txt\" \"\")\n",
        include_str!("adr0196/files_header.hs")
    );
    let run = run_wasi(&compile(&src), b"");
    let expected = "open: permission denied a.txt\nwrite: unsupported operation a.txt\n";
    assert_output("wasm32-wasip1", &run, 0, expected, b"");
}

fn is_administrator() -> bool {
    let id = Command::new("id").arg("-u").output().expect("id");
    String::from_utf8_lossy(&id.stdout).trim() == "0"
}

#[test]
fn adr0196_i8_waiting_tells_the_end_of_the_input() {
    let src = r#"module Main where
import Control.Exception (try)
import System.IO
import System.IO.Error

main :: IO ()
main = do
  r <- try (hWaitForInput stdin 0)
  print (either isEOFError id r)
  print (either (const "exception") (const "value") r)
"#;
    let linked = Linked::new(src);
    let input = linked.dir.join("input");
    for (bytes, expected) in [("", "True\n\"exception\"\n"), ("x", "True\n\"value\"\n")] {
        fs::write(&input, bytes).expect("write input");
        let run = linked
            .command()
            .stdin(fs::File::open(&input).expect("open input"))
            .output()
            .expect("run");
        assert_output("linked with C", &run, 0, expected, b"");
    }
}

#[test]
fn adr0196_i9_arguments_round_trip_to_paths() {
    let src = include_str!("adr0196/arguments.hs");
    let env = [("ADR0196_EMPTY", ""), ("ADR0196_VALUE", "v=\u{E9}")];
    let expected = |args: &str, name: &str| {
        format!(
            "{args}\n{name}\nJust \"\"\nJust \"v=\\233\"\nNothing\nNothing\n\"v=\\233\"\nTrue\n"
        )
    };
    let wasi = run_wasi_with(&compile(src), b"", &["a", "b c", "", "\u{E9}"], &env);
    let args = r#"["a","b c","","\233"]"#;
    assert_output("wasm32-wasip1", &wasi, 0, &expected(args, "main.wasm"), b"");
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let bytes = |b: &'static [u8]| OsStr::from_bytes(b);
        let linked = Linked::new(src);
        let run_args = run(
            linked
                .command()
                .args([bytes(b"a"), bytes(b"b c"), bytes(b""), bytes(b"a\xFFb")])
                .envs(env),
            b"",
        );
        let args = r#"["a","b c","","a\56575b"]"#;
        assert_output("linked with C", &run_args, 0, &expected(args, "main"), b"");

        // The file systems of macOS refuse a name that is not UTF-8.
        let name: &[u8] = if cfg!(target_os = "linux") {
            b"n\xFFm"
        } else {
            "n\u{3042}m".as_bytes()
        };
        let linked = Linked::new(include_str!("adr0196/argument_file.hs"));
        let run = run(linked.command().arg(OsStr::from_bytes(name)), b"");
        assert_output("file", &run, 0, "written", b"");
        let written = fs::read(linked.dir.join(OsStr::from_bytes(name))).expect("read file");
        assert_eq!(written, b"written");
    }
}

/// The input and output of `runServer` of peg-lsp and of the rule of peg-hooks.
#[test]
fn adr0196_a4_programs_of_peg_hs() {
    let server = Linked::new(include_str!("adr0196/server.hs"));
    let long = [b'x'; 300];
    let too_long = "server: message too long \u{E9}\n".as_bytes();
    let whole: &[u8] = b"ab\ncde\nfgh\nexit\nzz\n";
    for (stdin, code, stdout, stderr) in [
        (whole, 0, "2\r\n3\r\n3\r\n", &b""[..]),
        (&long[..], 1, "", too_long),
    ] {
        let run = run(&mut server.command(), stdin);
        assert_output("server", &run, code, stdout, stderr);
    }

    // The diagnostics follow a pause in the input.
    let mut child = server
        .command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut stdout = child.stdout.take().expect("stdout");
    std::thread::scope(|scope| {
        let first = scope.spawn(move || {
            stdin.write_all(b"ab\ncde\n").expect("write");
            let mut first = [0; 17];
            stdout.read_exact(&mut first).expect("read");
            stdin.write_all(b"exit\n").expect("write");
            first
        });
        assert_eq!(wait_within_a_minute(&mut child).code(), Some(0));
        let first = first.join().expect("first answers");
        assert_eq!(first, *b"2\r\n3\r\npending 2\r\n");
    });

    let rule = Linked::new(include_str!("adr0196/rule.hs"));
    let run = run(&mut rule.command(), b"");
    assert_output(
        "rule",
        &run,
        1,
        "[[\"%module \\12354\",\"rule\"],[],[]]\nmodule \u{E9} %module \u{3042}\nrule\n",
        "warning: \u{3042}\nno module\nin the grammar\n".as_bytes(),
    );
}

/// ADR 0197, section 11: a program of `adr0196/input`, its input, and what GHC 9.10.3 writes to
/// the standard output.
macro_rules! input {
    ($name:literal) => {
        (
            include_str!(concat!("adr0196/input/", $name, ".hs")),
            include_bytes!(concat!("adr0196/input/", $name, ".in")).as_slice(),
            include_str!(concat!("adr0196/input/", $name, ".out")),
        )
    };
}

/// `getChar`, `getLine`, `getContents`, `interact`, `readIO` and `readLn`.
#[test]
fn adr0197_i11_standard_input_matches_ghc() {
    let programs = [
        (input!("lines"), true),
        (input!("interact"), true),
        (input!("end"), false),
        (input!("cut"), false),
        (input!("bad_line"), true),
        (input!("bad_char"), true),
    ];
    for ((src, stdin, stdout), succeeds) in programs {
        let linked = run(&mut Linked::new(src).command(), stdin);
        let wasi = run_wasi(&compile(src), stdin);
        for (kind, run) in [("native", linked), ("wasm32-wasip1", wasi)] {
            assert_eq!(run.status.success(), succeeds, "{kind}: {run:?}\n{src}");
            assert_eq!(
                String::from_utf8_lossy(&run.stdout),
                stdout,
                "{kind}\n{src}"
            );
        }
    }
}

/// `hGetChar`, `hGetLine` and `hGetContents` of a file, and of binary input.
#[test]
fn adr0197_i11_other_handles_match_ghc() {
    let (src, stdin, stdout) = input!("handles");
    let run = run(&mut Linked::new(src).command(), stdin);
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), stdout);
}

#[test]
fn adr0379_i1_i2_i3_a1_a2_reads_lazy_text_files() {
    let linked = Linked::new(
        r#"
module Main where
import Control.Exception (IOException, evaluate, try)
import Data.Int (Int64)
import qualified Data.Text.Lazy as L
import qualified Data.Text.Lazy.IO as TL
import System.IO (IOMode(WriteMode), hClose, openFile)
import System.IO.Error (isDoesNotExistError)

main :: IO ()
main = do
  missing <- try (TL.readFile "missing") :: IO (Either IOException L.Text)
  print (either isDoesNotExistError (const False) missing)
  empty <- TL.readFile "empty"
  print (L.null empty)
  hClose =<< openFile "empty" WriteMode
  valid <- TL.readFile "valid"
  print (L.unpack (L.drop 4094 valid))
  hClose =<< openFile "valid" WriteMode
  invalid <- TL.readFile "invalid"
  print (L.head invalid)
  print (L.head invalid)
  result <- try (evaluate (L.length invalid)) :: IO (Either IOException Int64)
  print (either (const True) (const False) result)
  hClose =<< openFile "invalid" WriteMode
  putStrLn "closed"
"#,
    );
    fs::write(linked.dir.join("empty"), b"").expect("write empty");
    let mut valid = vec![b'a'; 4095];
    valid.extend_from_slice("あ\nz".as_bytes());
    fs::write(linked.dir.join("valid"), valid).expect("write valid");
    let mut invalid = vec![b'a'; 65536];
    invalid.push(255);
    fs::write(linked.dir.join("invalid"), invalid).expect("write invalid");

    let run = run(&mut linked.command(), b"");
    assert_output(
        "lazy text input",
        &run,
        0,
        "True\nTrue\n\"a\\12354\\nz\"\n'a'\n'a'\nTrue\nclosed\n",
        b"",
    );
}
