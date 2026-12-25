//! Root ADR 0216: threads of Haskell, `MVar` and `System.Process`. The programs are in `adr0216/*.hs`, and
//! `adr0216/*.out` is what they print with GHC 9.10.3.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, RtHostEffects, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::{compile_to_host_native_exe, remove_system_effects};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const BLOCKED: &str = "thread blocked indefinitely in an MVar operation";

/// A directory of its own, which ends with the value.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("mimoid_hs_adr0216_{}_{seq}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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

fn effects(module: &FrontendCoreModule) -> Vec<&str> {
    module.host_effects.iter().map(|e| e.op.as_str()).collect()
}

fn thread_effects(module: &FrontendCoreModule) -> Vec<&str> {
    let mut found = effects(module);
    found.retain(|op| op.starts_with("rt_thread_"));
    found
}

fn has(bytes: &[u8], name: &str) -> bool {
    bytes.windows(name.len()).any(|w| w == name.as_bytes())
}

/// Waits for a program. One that does not end in a minute is killed.
fn finish(mut child: Child) -> Output {
    fn read_all(mut pipe: impl Read) -> Vec<u8> {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).expect("read output");
        bytes
    }
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");
    std::thread::scope(|scope| {
        let stdout = scope.spawn(|| read_all(stdout));
        let stderr = scope.spawn(|| read_all(stderr));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("wait") {
                break status;
            }
            if start.elapsed() > Duration::from_secs(60) {
                child.kill().expect("kill");
                child.wait().expect("wait");
                panic!("the program did not end");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        Output {
            status,
            stdout: stdout.join().expect("read stdout"),
            stderr: stderr.join().expect("read stderr"),
        }
    })
}

fn start(command: &mut Command) -> Child {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run")
}

fn native_exe(module: &FrontendCoreModule, dir: &Dir) -> PathBuf {
    let exe = dir.0.join("main");
    compile_to_host_native_exe(module, native_target(), true, &exe).expect("link");
    exe
}

fn run(src: &str) -> Output {
    let dir = Dir::new();
    let exe = native_exe(&compile(src), &dir);
    finish(start(&mut Command::new(exe)))
}

fn assert_output(out: &Output, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), stdout);
    assert_eq!(String::from_utf8_lossy(&out.stderr), stderr);
}

/// `ProcessBytes.hs` is that of peg-hs, without a change (A2).
#[test]
fn adr0216_i2_child_outputs_are_read_at_once() {
    let mods = compile_program(&[
        (
            Path::new("Main.hs"),
            include_str!("adr0216/output_bytes.hs"),
        ),
        (
            Path::new("ProcessBytes.hs"),
            include_str!("adr0216/ProcessBytes.hs"),
        ),
    ])
    .expect("compile Haskell");
    let dir = Dir::new();
    let exe = native_exe(&link_frontend_modules(&mods).expect("link"), &dir);
    let out = finish(start(&mut Command::new(exe)));
    assert_output(&out, 0, include_str!("adr0216/output_bytes.out"), "");
}

#[test]
fn adr0216_i7_exit_codes_are_remembered() {
    let out = run(include_str!("adr0216/processes.hs"));
    assert_output(&out, 0, include_str!("adr0216/processes.out"), "");
}

/// What `posix_spawnp` cannot do is an exception, and nothing is ignored.
#[test]
fn adr0216_i7_what_a_child_cannot_have_is_an_error() {
    let fields = [
        ("close_fds", "True"),
        ("create_group", "True"),
        ("delegate_ctlc", "True"),
        ("new_session", "True"),
        ("child_group", "Just 1"),
        ("child_user", "Just 1"),
    ];
    let mut source = "module Main where\nimport Control.Exception\nimport System.IO\n\
                      import System.Process\n\n\
                      start :: CreateProcess -> IO ()\n\
                      start cp = try (createProcess cp) >>= \\r -> case r of\n  \
                      Left e -> print (e :: IOException)\n  Right _ -> putStrLn \"made\"\n\n\
                      main :: IO ()\nmain = do\n"
        .to_owned();
    let mut expected = String::new();
    for (field, value) in fields {
        source.push_str(&format!(
            "  start (proc \"true\" []) {{ {field} = {value} }}\n"
        ));
        expected.push_str(&format!(
            "true: createProcess: unsupported operation ({field} is not supported)\n"
        ));
    }
    source.push_str("  start (proc \"echo\" [\"a\\0b\"])\n");
    expected
        .push_str("echo: createProcess: invalid argument (a string has the character U+0000)\n");
    // The streams are set one after another, so both are the standard error.
    source.push_str(
        "  (_, _, _, ph) <- createProcess (proc \"sh\" [\"-c\", \"echo to-err; echo to-out >&2\"])\n    \
         { std_out = UseHandle stderr, std_err = UseHandle stdout }\n  waitForProcess ph >>= print\n",
    );
    expected.push_str("ExitSuccess\n");
    let out = run(&source);
    assert_output(&out, 0, &expected, "to-err\nto-out\n");
}

#[test]
fn adr0216_i8_pipes_do_not_leak_to_other_children() {
    let out = run(include_str!("adr0216/pipes.hs"));
    assert_output(&out, 0, include_str!("adr0216/pipes.out"), "");
}

#[test]
fn adr0216_i3_mvar_values_are_delivered_in_order() {
    let out = run(include_str!("adr0216/order.hs"));
    assert_output(&out, 0, include_str!("adr0216/order.out"), "");
}

#[test]
fn adr0216_i4_thread_state_is_separate() {
    let out = run(include_str!("adr0216/state.hs"));
    assert_output(&out, 0, include_str!("adr0216/state.out"), "");
}

#[test]
fn adr0216_i4_uncaught_exceptions_end_only_their_thread() {
    let out = run(include_str!("adr0216/uncaught.hs"));
    let stderr = "mimoid: uncaught exception GHC.Internal.Exception.ErrorCall: boom\n\
                  mimoid: uncaught exception GHC.Internal.Exception.ExitCode: ExitFailure 3\n";
    assert_output(&out, 0, "end\n", stderr);
}

/// Compiles a file of `adr0216` with `mimoid-hs` and runs it.
fn run_with_cli(source: &str, configure: impl FnOnce(&mut Command, &Path)) -> Output {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/adr0216");
    let dir = Dir::new();
    let exe = dir.0.join("main");
    let mut command = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"));
    command.arg(sources.join(source)).arg("-o").arg(&exe);
    configure(&mut command, &dir.0);
    let built = command.output().expect("mimoid-hs");
    assert!(built.status.success(), "{built:?}");
    finish(start(&mut Command::new(exe)))
}

/// The C of `callbacks.c` calls the program back.
#[test]
fn adr0216_i4_callbacks_may_wait() {
    let out = run_with_cli("callbacks.hs", |command, _| {
        let c = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/adr0216/callbacks.c");
        command.args(["--c-source", c]);
    });
    assert_output(&out, 0, "15\n[10,30,60,100]\n", "");
}

/// The C code checks at each call of the host that the thread has the turn.
#[test]
fn adr0216_i1_only_the_thread_with_the_turn_runs() {
    use std::os::unix::fs::PermissionsExt;
    let out = run_with_cli("thunks.hs", |command, dir| {
        let cc = dir.join("cc.sh");
        fs::write(&cc, "#!/bin/sh\nexec cc -DT_CHECK_TURN \"$@\"\n").expect("write cc");
        fs::set_permissions(&cc, fs::Permissions::from_mode(0o755)).expect("chmod");
        command.env("CC", cc);
    });
    assert_output(&out, 0, include_str!("adr0216/thunks.out"), "");
}

#[test]
fn adr0216_i5_thunks_under_evaluation_are_waited_for() {
    let out = run(include_str!("adr0216/thunks.hs"));
    assert_output(&out, 0, include_str!("adr0216/thunks.out"), "");
}

/// A value that needs itself, in one thread and across two threads.
#[test]
fn adr0216_i5_cycles_are_still_reported() {
    let programs = [
        "x :: Int\nx = x + 1\n\nmain :: IO ()\nmain = forkIO (return ()) >> print x\n",
        "a, b :: Int\n\
         a = unsafePerformIO (threadDelay 5000 >> evaluate (b + 1))\n\
         b = unsafePerformIO (threadDelay 5000 >> evaluate (a + 1))\n\n\
         main :: IO ()\nmain = forkIO (print a) >> print b\n",
    ];
    for program in programs {
        let out = run(&format!(
            "module Main where\nimport Control.Concurrent\nimport Control.Exception\n\
             import System.IO.Unsafe\n\n{program}"
        ));
        assert!(!out.status.success(), "{program}: {out:?}");
        assert_eq!(out.stdout, b"", "{program}: {out:?}");
    }
}

#[test]
fn adr0216_i6_deadlock_raises_in_main() {
    let out = run(include_str!("adr0216/deadlock.hs"));
    let stderr = format!(
        "mimoid: uncaught exception GHC.Internal.Conc.BlockedIndefinitelyOnMVar: {BLOCKED}\n"
    );
    assert_output(&out, 1, include_str!("adr0216/deadlock.out"), &stderr);
}

#[test]
fn adr0216_i1_main_ends_without_waiting() {
    let start = Instant::now();
    let out = run(include_str!("adr0216/main_ends.hs"));
    assert_output(&out, 0, include_str!("adr0216/main_ends.out"), "");
    // The other thread sleeps for 50 seconds, and compiling takes a part of the time.
    assert!(start.elapsed() < Duration::from_secs(50));
}

#[test]
fn adr0216_i1_close_waits_for_a_read() {
    let dir = Dir::new();
    let exe = native_exe(&compile(include_str!("adr0216/close.hs")), &dir);
    let mut child = start(&mut Command::new(exe));
    let mut input = child.stdin.take().expect("stdin");
    // The program closes the handle before the input comes.
    let writer = std::thread::spawn(move || {
        for part in ["abc", "d\n"] {
            std::thread::sleep(Duration::from_millis(300));
            input.write_all(part.as_bytes()).expect("write");
        }
    });
    let out = finish(child);
    writer.join().expect("writer");
    assert_output(&out, 0, "closing\n\"abcd\\n\"\n", "");
}

/// A program that starts no thread keeps its code: neither the C nor the runtime has a part for
/// threads. One without C names the function that it cannot have.
#[test]
fn adr0216_i9_i10_programs_without_threads_have_no_lock() {
    let without = "module Main where\nimport Control.Concurrent\n\nmain :: IO ()\n\
                   main = newMVar 'a' >>= takeMVar >>= print\n";
    let with = "module Main where\nimport Control.Concurrent\n\nmain :: IO ()\n\
                main = forkIO (return ()) >> threadDelay 1\n";
    for (source, threads) in [(without, false), (with, true)] {
        let module = compile(source);
        assert_eq!(!thread_effects(&module).is_empty(), threads);
        let dir = Dir::new();
        let exe = fs::read(native_exe(&module, &dir)).expect("read");
        assert_eq!(has(&exe, "pthread_cond_wait"), threads);
        let object = compile_frontend_core(
            &module,
            &CompileOptions {
                target: native_target(),
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("compile")
        .artifact;
        assert_eq!(has(&object, "__mimoid_swap_thread_state"), threads);
    }
    for (main, name) in [
        ("forkIO (return ()) >> return ()", "forkIO"),
        ("threadDelay 1", "threadDelay"),
        ("getCurrentPid >>= print", "getCurrentPid"),
        ("createPipe >>= print", "createPipe"),
        ("spawnCommand \"true\" >> return ()", "createProcess"),
    ] {
        let module = compile(&format!(
            "module Main where\nimport Control.Concurrent\nimport System.Process\n\n\
             main :: IO ()\nmain = {main}\n"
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

fn wasip1(module: &FrontendCoreModule, emit: EmitKind, effects: RtHostEffects) -> Vec<u8> {
    let options = CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        emit,
        rt_host_effects: effects,
        optimize: true,
        ..CompileOptions::default()
    };
    compile_frontend_core(module, &options)
        .expect("compile")
        .artifact
}

#[test]
fn adr0216_i10_mvar_works_on_wasm() {
    let mut module = compile(include_str!("adr0216/alone.hs"));
    assert!(effects(&module).contains(&"rt_thread_fork"));
    remove_system_effects(&mut module, true);
    assert_eq!(thread_effects(&module), ["rt_thread_delay"]);
    let wasm = wasip1(&module, EmitKind::Exe, RtHostEffects::Wasi);
    assert!(has(&wasm, "poll_oneoff") && !has(&wasm, "rt_thread_"));
    let dir = Dir::new();
    let (program, runner) = (dir.0.join("main.wasm"), dir.0.join("run.mjs"));
    fs::write(&program, wasm).expect("write wasm");
    fs::write(
        &runner,
        "import fs from 'node:fs';\n\
         import { WASI } from 'node:wasi';\n\
         const wasi = new WASI({ version: 'preview1', returnOnExit: true });\n\
         const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));\n\
         process.exitCode = wasi.start(new WebAssembly.Instance(module, wasi.getImportObject()));\n",
    )
    .expect("write runner");
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(&runner).arg(&program);
    let begin = Instant::now();
    let out = finish(start(&mut node));
    let expected = format!(
        "2\n\"{BLOCKED}\"\nforkIO: unsupported operation\n\
         true: callProcess: posix_spawnp: unsupported operation\nFalse\n1\n"
    );
    assert_output(&out, 0, &expected, "");
    // `threadDelay 30000`.
    assert!(begin.elapsed() >= Duration::from_millis(30));

    // A library imports nothing for threads, and `threadDelay` is an exception.
    let source = "module Lib where\nimport Control.Concurrent\nimport Control.Exception\n\n\
                  sleep :: Int -> IO Bool\n\
                  sleep n = fmap failed (try (threadDelay n >> forkIO (return ())))\n  \
                  where failed r = either (\\e -> const True (e :: IOException)) (const False) r\n";
    let mods =
        compile_program_with_exports(&[(Path::new("Lib.hs"), source)], &["sleep".to_owned()])
            .expect("compile library");
    let library = link_frontend_modules(&mods).expect("link");
    assert_eq!(thread_effects(&library), [""; 0]);
}

#[test]
fn adr0216_i11_atomic_updates_are_not_lost() {
    let out = run(include_str!("adr0216/atomic.hs"));
    assert_output(&out, 0, include_str!("adr0216/atomic.out"), "");
}
