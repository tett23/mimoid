//! ADR 0302: the work of the cycle collection grows with the size of the program.

use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Four forms of cycles, each made with the size `n`.
const FORMS: &str = r#"module Main (dropped, chain, large, kept) where

fibs :: Int -> Int
fibs k = let xs = k : 1 : zipWith (+) xs (tail xs) in xs !! 20
{-# NOINLINE fibs #-}

-- Makes `n` small cycles and drops each.
dropped :: Int -> Int
dropped n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = let t = s + fibs k `mod` 7 in t `seq` go (k - 1) t

-- One cycle of `n` cells.
chain :: Int -> Int
chain n = let xs = build n xs in len xs 0

build :: Int -> [Int] -> [Int]
build 0 _ = [0]
build n r = n : rest n r

rest :: Int -> [Int] -> [Int]
rest n r = if n < 0 then r else build (n - 1) r

len :: [Int] -> Int -> Int
len [] a = a
len (_ : t) a = let b = a + 1 in b `seq` len t b

pair :: [Int] -> Int -> Int
pair big k = let xs = (k, big) : xs in case head (drop 2 xs) of (a, b) -> a + head b
{-# NOINLINE pair #-}

-- Makes `n` cycles that hold a live list of `n` cells.
large :: Int -> Int
large n = sum big `seq` go n 0
  where
    big = [1 .. n]
    go :: Int -> Int -> Int
    go 0 s = s + length big
    go k s = let t = s + pair big k in t `seq` go (k - 1) t

cycle2 :: Int -> [Int]
cycle2 k = let xs = k : (k + 1) : xs in xs
{-# NOINLINE cycle2 #-}

-- Keeps `n` cycles until the end.
kept :: Int -> Int
kept n = total (make n []) 0
  where
    make :: Int -> [[Int]] -> [[Int]]
    make 0 acc = acc
    make k acc = let c = cycle2 k in c `seq` make (k - 1) (c : acc)
    total :: [[Int]] -> Int -> Int
    total [] a = a
    total (c : cs) a = let b = a + sum (take 3 c) in b `seq` total cs b
"#;

const NAMES: [&str; 4] = ["dropped", "chain", "large", "kept"];
const SIZES: [u32; 2] = [2_000, 16_000];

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

fn library(target: TargetTriple) -> Vec<u8> {
    let names = NAMES.map(str::to_owned);
    let mods = compile_program_with_exports(&[SourceText::utf8("Main.hs", FORMS)], &names)
        .expect("compile Haskell");
    let mut opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    // The outputs with the check also export the state of the collection.
    opts.cycle_settings.check = true;
    compile_frontend_core(&mods[0], &opts)
        .expect("compile library")
        .artifact
}

/// Checks one line of the output for each form: the fields that the collections read for the
/// small and the large size.
fn check_growth(what: &str, cmd: &mut Command) {
    let out = cmd.output().expect("run");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{what}: {:?}: {text}{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(text.lines().count(), NAMES.len(), "{what}: {text}");
    for (name, line) in NAMES.iter().zip(text.lines()) {
        let read: Vec<u64> = line
            .split_whitespace()
            .map(|n| n.parse().expect("a number"))
            .collect();
        assert!(
            read[0] > 0 && read[1] <= 12 * read[0],
            "{what}, {name}: {read:?} fields for the sizes {SIZES:?}"
        );
    }
}

fn run_native(dir: &Path, target: TargetTriple) {
    fs::write(dir.join("libprog.a"), library(target)).expect("write library");
    let protos: String = NAMES
        .iter()
        .map(|n| format!("extern int64_t {n}(int64_t);\n"))
        .collect();
    let driver = format!(
        "#include <stdint.h>\n#include <stdio.h>\n{protos}\
         extern void __mimoid_collect_cycles(void);\n\
         extern const uint64_t *__mimoid_test_cycle_state(void);\n\
         static uint64_t work(int64_t (*f)(int64_t), int64_t n) {{\n\
         uint64_t before = __mimoid_test_cycle_state()[9];\n\
         f(n << 1 | 1);\n\
         __mimoid_collect_cycles();\n\
         return __mimoid_test_cycle_state()[9] - before;\n\
         }}\n\
         int main(void) {{\n\
         int64_t (*const forms[])(int64_t) = {{{names}}};\n\
         for (int i = 0; i < {count}; i++) {{\n\
         uint64_t small = work(forms[i], {small}), large = work(forms[i], {large});\n\
         printf(\"%llu %llu\\n\", (unsigned long long)small, (unsigned long long)large);\n\
         }}\n\
         return 0;\n\
         }}\n",
        names = NAMES.join(", "),
        count = NAMES.len(),
        small = SIZES[0],
        large = SIZES[1],
    );
    fs::write(dir.join("driver.c"), driver).expect("write driver");
    let cc = Command::new("cc")
        .current_dir(dir)
        .args(["-pthread", "driver.c", "libprog.a", "-o", "driver"])
        .output()
        .expect("invoke cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    check_growth("native", &mut Command::new(dir.join("driver")));
}

fn run_wasm(dir: &Path) {
    fs::write(dir.join("prog.wasm"), library(TargetTriple::Wasm32Wasip1)).expect("write wasm");
    let js = format!(
        "import fs from 'node:fs';\n\
         const wasm = await WebAssembly.compile(fs.readFileSync(process.argv[2]));\n\
         const imports = {{}};\n\
         for (const {{ module, name }} of WebAssembly.Module.imports(wasm))\n\
         (imports[module] ??= {{}})[name] ??= () => 0n;\n\
         const e = (await WebAssembly.instantiate(wasm, imports)).exports;\n\
         const read = () => new DataView(e.memory.buffer)\n\
         .getBigUint64(e.__mimoid_test_cycle_state() + 72, true);\n\
         function work(f, n) {{\n\
         const before = read();\n\
         f((n << 1n) | 1n);\n\
         e.__mimoid_collect_cycles();\n\
         return read() - before;\n\
         }}\n\
         for (const name of {NAMES:?})\n\
         console.log(`${{work(e[name], {small}n)}} ${{work(e[name], {large}n)}}`);\n",
        small = SIZES[0],
        large = SIZES[1],
    );
    fs::write(dir.join("run.mjs"), js).expect("write runner");
    check_growth(
        "wasm",
        Command::new("node")
            .arg(dir.join("run.mjs"))
            .arg(dir.join("prog.wasm")),
    );
}

#[test]
fn adr0302_i1_a1_collection_work_grows_with_the_program() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0302_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    if let Some(target) = host_target() {
        run_native(&dir, target);
    }
    run_wasm(&dir);
    let _ = fs::remove_dir_all(&dir);
}
