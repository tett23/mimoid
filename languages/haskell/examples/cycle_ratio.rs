//! Prints how much the cycle collection costs, as the largest ratio to the output without it
//! (ADR 0209 A2, A3, A5, A7). `bin/adr0209-ratio` runs it for the nightly budgets. `refs`
//! compares with the output that leaves mutable cells out of the collection.
//!
//! usage: cycle_ratio cycles|plain|refs|memory

use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::path::Path;
use std::process::Command;

const LOOP: &str = "
run :: Int -> Int
run n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = let t = s + f k `mod` 1000003 in t `seq` go (k - 1) t
";

/// Programs that make cycles: a function `f`, and how often it runs.
const CYCLES: [(&str, &str, u32); 4] = [
    (
        "fibs",
        "f :: Int -> Int\nf k = let fibs = k : 1 : zipWith (+) fibs (tail fibs) in fibs !! 20",
        2000,
    ),
    (
        "ones",
        "f :: Int -> Int\nf k = let xs = k : xs in head (drop 5 xs)",
        10000,
    ),
    (
        "table",
        "f :: Int -> Int\nf k = xs !! 9\n  where\n    xs = [if i == 0 then k else xs !! (i - 1) + 1 | i <- [0 .. 9]]",
        2000,
    ),
    (
        "mutual",
        "f :: Int -> Int\nf k = sum (take 5 xs)\n  where\n    xs = k : ys\n    ys = (k + 1) : xs",
        5000,
    ),
];

/// The hot path of `Dup` and `Drop`, without a cycle.
const PLAIN: [(&str, &str, u32); 1] = [(
    "plain",
    "data E = N Int | A E E | M E E | V

ev :: Int -> E -> Int
ev _ (N n) = n
ev v V = v
ev v (A a b) = ev v a + ev v b
ev v (M a b) = (ev v a * ev v b) `mod` 65521

d :: E -> E
d (N _) = N 0
d V = N 1
d (A a b) = A (d a) (d b)
d (M a b) = A (M (d a) b) (M a (d b))

mk :: Int -> E
mk 0 = V
mk n = if even n then A (mk (n - 1)) (N n) else M (mk (n - 1)) (A V (N n))

f :: Int -> Int
f k = ev k (d (mk 40))",
    100,
)];

/// Mutable cells that are not on a cycle.
const REFS: [(&str, &str, u32); 1] = [(
    "refs",
    "cnt :: Int -> Int
cnt n = runST (do { r <- newSTRef 0; go r n; readSTRef r })
  where
    go r 0 = return ()
    go r k = do { modifySTRef' r (+ k); go r (k - 1) }

loop :: Int -> Int -> Int
loop 0 s = s
loop k s = let t = s + cnt 20 in t `seq` loop (k - 1) t

run :: Int -> Int
run n = loop n 0 + unsafePerformIO (do
  r <- newIORef [0 :: Int]
  mapM_ (\\i -> modifyIORef r (\\xs -> i : take 5 xs)) [1 .. n]
  xs <- readIORef r
  return (sum xs))",
    20_000,
)];

/// The imports of `REFS`.
const IMPORTS: &str = "import Control.Monad.ST
import Data.IORef
import Data.STRef
import System.IO.Unsafe (unsafePerformIO)
";

/// A small cycle that holds a large live list.
const MEMORY: [(&str, &str, u32); 1] = [(
    "big",
    "big :: Int -> [Int]
big n = [1 .. n]
{-# NOINLINE big #-}

g :: [Int] -> Int -> Int
g xs k = let ys = (k, xs) : ys in case drop 2 ys of { ((a, b) : _) -> a + head b; [] -> 0 }
{-# NOINLINE g #-}

run :: Int -> Int
run n = let xs = big n in sum xs `seq` go xs n 0
  where
    go :: [Int] -> Int -> Int -> Int
    go xs 0 s = s + sum xs
    go xs k s = let t = s + g xs k in t `seq` go xs (k - 1) t",
    300_000,
)];

fn target() -> TargetTriple {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

/// Links the program, without or with the collection, or its part for mutable cells.
fn build(dir: &Path, mode: &str, name: &str, body: &str, times: u32, off: bool) -> String {
    let rest = if body.contains("\nrun ::") { "" } else { LOOP };
    let imports = if mode == "refs" { IMPORTS } else { "" };
    let src = format!("module Main (run) where\n\n{imports}\n{body}\n{rest}");
    let mods =
        compile_program_with_exports(&[SourceText::utf8("Main.hs", src)], &["run".to_owned()])
            .expect("compile Haskell");
    let mut opts = CompileOptions {
        target: target(),
        emit: EmitKind::StaticLib,
        run_stack_bytes: 0,
        ..CompileOptions::for_embedding()
    };
    if mode == "refs" {
        opts.cycle_settings.refs = !off;
    } else {
        opts.cycle_settings.off = off;
    }
    let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
    let name = format!("{name}-{off}");
    fs::write(dir.join(format!("{name}.a")), &lib.artifact).expect("write library");
    // The result goes to the standard output, with the memory after it. On Linux, `ru_maxrss`
    // starts at the size of the process that ran the driver.
    fs::write(
        dir.join("driver.c"),
        format!(
            "#include <stdint.h>\n#include <stdio.h>\n#include <sys/resource.h>\n\
             #ifdef __APPLE__\n#include <libproc.h>\n#include <unistd.h>\n#endif\n\
             extern int64_t run(int64_t);\n\
             int main(void) {{\n\
             int64_t v = run(({times}LL << 1) | 1);\n\
             struct rusage r;\n\
             getrusage(RUSAGE_SELF, &r);\n\
             long peak = r.ru_maxrss;\n\
             unsigned long long insns = 0;\n\
             #ifdef __APPLE__\n\
             struct rusage_info_v4 i;\n\
             if (!proc_pid_rusage(getpid(), RUSAGE_INFO_V4, (rusage_info_t *)&i)) insns = i.ri_instructions;\n\
             #else\n\
             char line[256];\n\
             FILE *f = fopen(\"/proc/self/status\", \"r\");\n\
             while (f && fgets(line, sizeof line, f)) sscanf(line, \"VmHWM: %ld\", &peak);\n\
             #endif\n\
             printf(\"%lld %ld %llu\\n\", (long long)v, peak, insns);\n\
             }}\n"
        ),
    )
    .expect("write driver");
    let status = Command::new("cc")
        .current_dir(dir)
        .args(["-O1", "-pthread", "driver.c"])
        .args([format!("{name}.a"), "-o".to_owned(), name.clone()])
        .status()
        .expect("invoke cc");
    assert!(status.success(), "link {name}");
    name
}

/// Runs the program: its value, its memory, and its instructions.
fn run(dir: &Path, name: &str, count: bool) -> (String, f64, f64) {
    let callgrind = count && cfg!(target_os = "linux");
    let mut cmd = if callgrind {
        let mut cmd = Command::new("valgrind");
        cmd.args(["--tool=callgrind", "--callgrind-out-file=/dev/null"]);
        cmd.arg(dir.join(name));
        cmd
    } else {
        Command::new(dir.join(name))
    };
    let out = cmd.output().expect("run");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name}: {err}");
    let line = String::from_utf8_lossy(&out.stdout).into_owned();
    let words: Vec<&str> = line.split_whitespace().collect();
    let number = |s: &str| s.replace(',', "").parse::<f64>().expect("a number");
    let insns = if callgrind {
        let collected = err
            .lines()
            .find_map(|l| l.split_once("Collected :"))
            .expect("the count of callgrind");
        number(collected.1.trim())
    } else {
        number(words[2])
    };
    (words[0].to_owned(), number(words[1]), insns)
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let programs: &[(&str, &str, u32)] = match mode.as_str() {
        "cycles" => &CYCLES,
        "plain" => &PLAIN,
        "refs" => &REFS,
        "memory" => &MEMORY,
        _ => panic!("usage: cycle_ratio cycles|plain|refs|memory"),
    };
    let dir = std::env::temp_dir().join(format!("mimoid_cycle_ratio_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let mut worst = 0.0f64;
    for &(name, body, times) in programs {
        let [without, with] = [true, false].map(|off| {
            let exe = build(&dir, &mode, name, body, times, off);
            let runs: Vec<_> = (0..3).map(|_| run(&dir, &exe, mode != "memory")).collect();
            let least = |of: fn(&(String, f64, f64)) -> f64| {
                runs.iter().map(of).fold(f64::INFINITY, f64::min)
            };
            let cost = if mode == "memory" {
                least(|r| r.1)
            } else {
                least(|r| r.2)
            };
            (runs[0].0.clone(), cost)
        });
        assert_eq!(without.0, with.0, "{name}: the values differ");
        eprintln!("{name}: {} -> {}", without.1, with.1);
        worst = worst.max(with.1 / without.1);
    }
    let _ = fs::remove_dir_all(&dir);
    println!("{worst:.3}");
}
