//! ADR 0182: Haskell programs run on a reserved large stack natively, and in a `Worker` with a
//! 1 GiB stack on Node.js.
//!
//! One program reads its depths from the lengths of `n.bin` (for `foldr` and `foldl`) and
//! `m.bin` (for `strictLen` and the ADR 0157 example), so one build runs at every depth.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, DEFAULT_RUN_STACK_BYTES, EmitKind, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe_with_options};
use mimoid_lang_common::harness::{run_wasm_in_worker, run_wasm_on_main_thread};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

const SRC: &str = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString as BS
import qualified Data.Text as T

strictLen :: Int -> [a] -> Int
strictLen acc [] = acc
strictLen acc (x:xs) = x `seq` strictLen (acc + 1) xs

main :: IO ()
main = do
  a <- BS.readFile "n.bin"
  b <- BS.readFile "m.bin"
  let n = BS.length a
  let m = BS.length b
  print (foldr (+) 0 (replicate n (1 :: Int)))
  print (foldl (+) 0 (replicate n (1 :: Int)))
  print (strictLen 0 (map (+1) (replicate m (1 :: Int))))
  print (foldr (\x acc -> x > 10 || acc) False [(1 :: Int) ..])
  print (take 3 (foldr (:) [] [(1 :: Int) ..]))
  print (foldl (\_ x -> x) 0 [error "boom", 1 :: Int])
  print (T.length (T.concat (replicate m ("line" :: T.Text))))
"#;

/// The output for depth `n` of `foldr` and `foldl` and depth `m` of the others.
fn expected(n: usize, m: usize) -> String {
    format!("{n}\n{n}\n{m}\nTrue\n[1,2,3]\n1\n{}\n", 4 * m)
}

fn linked_program() -> FrontendCoreModule {
    let mods = compile_program(&[SourceText::utf8("Main.hs", SRC)]).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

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

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0182_{tag}_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// A directory with `n.bin` and `m.bin` of lengths `n` and `m`.
fn inputs(n: usize, m: usize) -> PathBuf {
    let dir = temp_dir("in");
    fs::write(dir.join("n.bin"), vec![0u8; n]).expect("write n.bin");
    fs::write(dir.join("m.bin"), vec![0u8; m]).expect("write m.bin");
    dir
}

fn run_native(exe: &Path, n: usize, m: usize) -> Output {
    let dir = inputs(n, m);
    let out = Command::new(exe)
        .current_dir(&dir)
        .output()
        .expect("run native");
    let _ = fs::remove_dir_all(&dir);
    out
}

fn run_wasm(wasm: &[u8], n: usize, m: usize, worker: bool) -> Output {
    let dir = inputs(n, m);
    let (np, mp) = (dir.join("n.bin"), dir.join("m.bin"));
    let files = [("n.bin", np.as_path()), ("m.bin", mp.as_path())];
    let out = if worker {
        run_wasm_in_worker(wasm, &files)
    } else {
        run_wasm_on_main_thread(wasm, &files)
    };
    let _ = fs::remove_dir_all(&dir);
    out
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn assert_prints(out: &Output, want: &str, what: &str) {
    assert!(
        out.status.success() && stdout(out) == want,
        "{what}: status={:?}\nstdout={}\nwant={want}\nstderr={}",
        out.status,
        stdout(out),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
fn signal_of(out: &Output) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    out.status.signal()
}

#[cfg(not(unix))]
fn signal_of(_out: &Output) -> Option<i32> {
    None
}

fn assert_signal(out: &Output, what: &str) {
    let sig = signal_of(out);
    assert!(
        sig.is_some(),
        "{what}: expected a signal, got status={:?} stdout={}",
        out.status,
        stdout(out)
    );
    eprintln!("{what}: signal {}", sig.unwrap_or_default());
}

/// The C shim: the program as a static library that the shim's `main` calls.
fn c_shim(
    program: &FrontendCoreModule,
    target: TargetTriple,
    run_stack_bytes: u64,
    dir: &Path,
    name: &str,
) -> PathBuf {
    let exe = dir.join(name);
    let opts = CompileOptions {
        target,
        run_stack_bytes,
        ..CompileOptions::default()
    };
    compile_to_host_native_exe_with_options(program, &opts, &exe).expect("compile C shim");
    exe
}

/// `EmitKind::Exe`: mimoid writes the executable and its entry.
fn exe(
    program: &FrontendCoreModule,
    target: TargetTriple,
    run_stack_bytes: u64,
    dir: &Path,
    name: &str,
) -> PathBuf {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        run_stack_bytes,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(program, &opts).expect("compile exe");
    let path = dir.join(name);
    fs::write(&path, &out.artifact).expect("write exe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod exe");
    }
    path
}

fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    // The compiler recurses on deep expressions; give it the stack the CLI gives it.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, f)
            .expect("spawn")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[test]
fn adr0182_i1_i2_i3_native_run_stack() {
    let Some(target) = host_target() else {
        return;
    };
    on_big_stack(|| {
        let program = linked_program();
        let dir = temp_dir("native");
        // The six outputs are independent; build them in parallel to stay in the CI time.
        let (p, d) = (&program, dir.as_path());
        let build = move |shim: bool, run_stack_bytes: u64, name: &'static str| {
            if shim {
                c_shim(p, target, run_stack_bytes, d, name)
            } else {
                exe(p, target, run_stack_bytes, d, name)
            }
        };
        let specs = [
            (true, DEFAULT_RUN_STACK_BYTES, "shim"),
            (true, 0, "shim0"),
            (false, DEFAULT_RUN_STACK_BYTES, "exe"),
            (false, 0, "exe0"),
            (false, 1 << 56, "exe_huge"),
            (false, 2 << 20, "exe_min"),
        ];
        let built: Vec<PathBuf> = std::thread::scope(|scope| {
            let handles: Vec<_> = specs
                .iter()
                .map(|&(shim, bytes, name)| {
                    std::thread::Builder::new()
                        .stack_size(512 * 1024 * 1024)
                        .spawn_scoped(scope, move || build(shim, bytes, name))
                        .expect("spawn build")
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        });
        let [shim, shim0, exe_default, exe0, exe_huge, exe_min] =
            <[PathBuf; 6]>::try_from(built).expect("six outputs");

        // I3: the C shim runs every depth-200,000 case, three times alike.
        let deep = 200_000;
        for round in 0..3 {
            assert_prints(
                &run_native(&shim, deep, deep),
                &expected(deep, deep),
                &format!("C shim round {round}"),
            );
        }
        // Without the switch, the same input runs out of the 8 MiB stack.
        assert_signal(&run_native(&shim0, deep, 0), "C shim, run_stack_bytes = 0");

        // I1: the executable entry evaluates on the reserved stack.
        for n in [0, 1, deep] {
            assert_prints(
                &run_native(&exe_default, n, n),
                &expected(n, n),
                &format!("Exe depth {n}"),
            );
        }
        assert_signal(&run_native(&exe0, deep, 0), "Exe, run_stack_bytes = 0");
        assert_prints(&run_native(&exe_min, 1, 1), &expected(1, 1), "Exe, 2 MiB");
        // Using up the 2 MiB reservation ends at the guard pages with a signal.
        assert_signal(&run_native(&exe_min, deep, 0), "Exe, 2 MiB used up");

        // I2: when the reservation fails, the program runs as with run_stack_bytes = 0.
        let huge = run_native(&exe_huge, 100, 100);
        let zero = run_native(&exe0, 100, 100);
        assert_prints(&huge, &expected(100, 100), "Exe, 1 << 56");
        assert_eq!(huge.stdout, zero.stdout, "I2 stdout");
        assert_eq!(huge.status.code(), zero.status.code(), "I2 exit code");
        let _ = fs::remove_dir_all(&dir);
    });
}

#[test]
fn adr0182_i7_i8_i9_wasm_and_default_stacks() {
    on_big_stack(|| {
        let program = linked_program();
        let wasm = compile_frontend_core(
            &program,
            &CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::StaticLib,
                ..CompileOptions::default()
            },
        )
        .expect("compile wasm")
        .artifact;

        // I7 and I8: in a Worker with a 1 GiB stack.
        let depth = 20_000;
        assert_prints(
            &run_wasm(&wasm, depth, depth, true),
            &expected(depth, depth),
            "Worker",
        );

        // I8 and I9: on the default stack of the Node.js main thread.
        assert_prints(
            &run_wasm(&wasm, 0, depth, false),
            &expected(0, depth),
            "Node.js main thread",
        );
        let overflow = run_wasm(&wasm, depth, 0, false);
        assert!(
            !overflow.status.success()
                && String::from_utf8_lossy(&overflow.stderr).contains("RangeError"),
            "foldr 20,000 on the Node.js main thread: status={:?} stderr={}",
            overflow.status,
            String::from_utf8_lossy(&overflow.stderr)
        );

        // I8 and I9: the C shim without the switch.
        if let Some(target) = host_target() {
            let dir = temp_dir("shim0");
            let shim0 = c_shim(&program, target, 0, &dir, "shim0");
            assert_prints(
                &run_native(&shim0, 0, depth),
                &expected(0, depth),
                "C shim, run_stack_bytes = 0",
            );
            let _ = fs::remove_dir_all(&dir);
        }
    });
}
