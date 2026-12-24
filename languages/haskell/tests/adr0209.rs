//! ADR 0209: values that refer to themselves are reclaimed once nothing uses them.
//!
//! The expected results are those of GHC 9.14.1. Each test links a library with a driver in C,
//! because only the outputs that release values reclaim cycles, and then runs the same program
//! as a WebAssembly library in Node.js.

use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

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

fn temp_dir() -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mimoid_adr0209_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// The settings of the collection: the smallest number of new candidates, or every candidate.
#[derive(Clone, Copy, Debug)]
enum Start {
    Default,
    After(u32),
    Always,
}

fn options(target: TargetTriple, start: Start) -> CompileOptions {
    let mut opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    opts.cycle_settings.check = true;
    match start {
        Start::Default => {}
        Start::After(made) => opts.cycle_settings.min_made = made,
        Start::Always => opts.cycle_settings.every_time = true,
    }
    opts
}

/// Runs the drivers, in C and in JavaScript, with a library that exports `exports` of `src`,
/// all `Int -> Int`.
fn run_drivers(src: &str, exports: &[&str], starts: &[Start], driver: &str, js: &str) {
    let names: Vec<String> = exports.iter().map(|&e| e.to_owned()).collect();
    let mods = compile_program_with_exports(&[SourceText::utf8("Main.hs", src)], &names)
        .expect("compile Haskell");
    for &start in starts {
        let opts = options(TargetTriple::Wasm32Wasip1, start);
        let lib = compile_frontend_core(&mods[0], &opts).expect("compile wasm");
        run_node(&lib.artifact, js, &format!("{start:?}"));
    }
    let Some(target) = host_target() else {
        return;
    };
    for &start in starts {
        let lib =
            compile_frontend_core(&mods[0], &options(target, start)).expect("compile library");
        let dir = temp_dir();
        fs::write(dir.join("libprog.a"), &lib.artifact).expect("write library");
        let protos: String = exports
            .iter()
            .map(|e| format!("extern int64_t {e}(int64_t);\n"))
            .collect();
        let driver = format!(
            "#include <pthread.h>\n#include <stdint.h>\n#include <stdio.h>\n\
             #include <sys/resource.h>\n\
             extern int64_t __mimoid_heap_in_use(void);\n\
             extern void __mimoid_reset_heap(void);\n\
             extern void __mimoid_drop(int64_t);\n\
             extern void __mimoid_collect_cycles(void);\n\
             extern const uint64_t *__mimoid_test_cycle_state(void);\n\
             #define COLLECTIONS (__mimoid_test_cycle_state()[8])\n\
             #define INT(n) (((int64_t)(n) << 1) | 1)\n\
             #define CHECK(got, want) do {{ long long g = (long long)(got), w = (long long)(want); \\\n\
             if (g != w) {{ printf(\"line %d: %lld, not %lld\\n\", __LINE__, g, w); return 1; }} \\\n\
             }} while (0)\n{protos}{driver}"
        );
        fs::write(dir.join("driver.c"), driver).expect("write driver");
        let cc = Command::new("cc")
            .current_dir(&dir)
            .args(["-pthread", "driver.c", "libprog.a", "-o", "driver"])
            .output()
            .expect("invoke cc");
        assert!(
            cc.status.success(),
            "{}",
            String::from_utf8_lossy(&cc.stderr)
        );
        let out = Command::new(dir.join("driver")).output().expect("run");
        let _ = fs::remove_dir_all(&dir);
        assert!(
            out.status.success(),
            "{start:?}: {:?}: {}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Runs `js` with the exports of the module in `e`.
fn run_node(wasm: &[u8], js: &str, what: &str) {
    let dir = temp_dir();
    fs::write(dir.join("prog.wasm"), wasm).expect("write wasm");
    let js = format!(
        "import fs from 'node:fs';\n\
         const wasm = await WebAssembly.compile(fs.readFileSync(process.argv[2]));\n\
         const imports = {{ wasi_snapshot_preview1: {{\n\
         proc_exit: (code) => process.exit(code || 1), fd_write: () => 0 }} }};\n\
         for (const {{ module, name }} of WebAssembly.Module.imports(wasm))\n\
         (imports[module] ??= {{}})[name] ??= () => 0n;\n\
         const e = (await WebAssembly.instantiate(wasm, imports)).exports;\n\
         const INT = (n) => (BigInt(n) << 1n) | 1n;\n\
         const collections = () => Number(new DataView(e.memory.buffer)\n\
         .getBigUint64(e.__mimoid_test_cycle_state() + 64, true));\n\
         const inUse = () => e.__mimoid_heap_in_use();\n\
         const collect = () => e.__mimoid_collect_cycles();\n\
         function check(got, want) {{\n\
         if (got !== want) throw new Error(`${{got}}, not ${{want}}`);\n\
         }}\n{js}"
    );
    fs::write(dir.join("run.mjs"), js).expect("write runner");
    let out = Command::new("node")
        .arg(dir.join("run.mjs"))
        .arg(dir.join("prog.wasm"))
        .output()
        .expect("invoke node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "wasm, {what}: {:?}: {}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The forms of the table of stages, one function each, and the results for an argument `k`.
const SHAPES: &str = r#"module Main (one, both, table, fixed, tied, closures, solved, thrown, plain) where

import Control.Exception
import Data.Function (fix)
import System.IO.Unsafe (unsafePerformIO)

one :: Int -> Int
one k = let xs = k : xs in sum (take 5 xs)

both :: Int -> Int
both k = sum (take 5 xs)
  where
    xs = k : ys
    ys = (k + 1) : xs

table :: Int -> Int
table k = xs !! 9
  where
    xs = [if i == 0 then k else xs !! (i - 1) + 1 | i <- [0 .. 9]]

fixed :: Int -> Int
fixed k = sum (take 5 (fix (\r -> k : (k + 1) : r)))

data Node = Node Int Node

tied :: Int -> Int
tied k = third a
  where
    a = Node k b
    b = Node (k + 1) c
    c = Node (k + 2) a
    third (Node _ (Node _ (Node n (Node m _)))) = n + m

data Fun = Fun (Int -> Int)

call :: Fun -> Int -> Int
call (Fun g) = g

closures :: Int -> Int
closures k = call (head fs) 5
  where
    fs =
      [ Fun (\n -> if n <= 0 then k else call (fs !! 1) (n - 1)),
        Fun (\n -> if n <= 0 then k + 1 else call (head fs) (n - 1))
      ]

solved :: Int -> Int
solved k = snd p
  where
    p = (k + 1, fst p * 2)

thrown :: Int -> Int
thrown k = unsafePerformIO $ do
  r <- try (evaluate (xs !! 5)) :: IO (Either ErrorCall Int)
  return (case r of { Left _ -> k; Right v -> v })
  where
    xs = map (\i -> if i == 3 then error "boom" else if i == 0 then k else xs !! (i - 1) + 1) [0 .. 9]

plain :: Int -> Int
plain k = sum (map (+ k) [1 .. 20])
"#;

const SHAPE_NAMES: [&str; 9] = [
    "one", "both", "table", "fixed", "tied", "closures", "solved", "thrown", "plain",
];

/// `want(i, k)` is the result of the shape `i`.
const SHAPE_TABLE: &str = "typedef int64_t (*shape)(int64_t);\n\
     static const shape shapes[] = {one, both, table, fixed, tied, closures, solved, thrown, plain};\n\
     static int64_t want(int i, int64_t k) {\n\
     const int64_t w[] = {5 * k, 5 * k + 2, k + 9, 5 * k + 2, 2 * k + 2, k + 1, 2 * k + 2, k, 20 * k + 210};\n\
     return w[i];\n\
     }\n";

const SHAPE_TABLE_JS: &str = "const shapes = [e.one, e.both, e.table, e.fixed, e.tied, \
     e.closures, e.solved, e.thrown, e.plain];\n\
     const want = (i, k) => INT([5 * k, 5 * k + 2, k + 9, 5 * k + 2, 2 * k + 2, k + 1, \
     2 * k + 2, k, 20 * k + 210][i]);\n";

#[test]
fn adr0209_i1_results_do_not_depend_on_the_threshold() {
    let driver = format!(
        "{SHAPE_TABLE}int main(void) {{\n\
         for (int64_t k = 0; k < 300; k++)\n\
         for (int i = 0; i < 9; i++) CHECK(shapes[i](INT(k)), INT(want(i, k)));\n\
         __mimoid_reset_heap();\n\
         CHECK(__mimoid_heap_in_use(), 0);\n\
         for (int i = 0; i < 9; i++) CHECK(shapes[i](INT(7)), INT(want(i, 7)));\n\
         return 0;\n\
         }}\n"
    );
    let starts = [
        Start::Default,
        Start::After(1),
        Start::After(2),
        Start::Always,
    ];
    let js = format!(
        "{SHAPE_TABLE_JS}for (let k = 0; k < 300; k++)\n\
         for (let i = 0; i < 9; i++) check(shapes[i](INT(k)), want(i, k));\n\
         e.__mimoid_reset_heap();\n\
         check(inUse(), 0n);\n\
         for (let k = 0; k < 300; k++)\n\
         for (let i = 0; i < 9; i++) check(shapes[i](INT(k)), want(i, k));\n"
    );
    run_drivers(SHAPES, &SHAPE_NAMES, &starts, &driver, &js);
}

#[test]
fn adr0209_i3_cycles_are_reclaimed() {
    let driver = format!(
        "{SHAPE_TABLE}int main(void) {{\n\
         for (int i = 0; i < 9; i++) {{\n\
         /* The first call may evaluate top-level values, which stay. */\n\
         shapes[i](INT(1));\n\
         __mimoid_collect_cycles();\n\
         int64_t before = __mimoid_heap_in_use();\n\
         for (int64_t k = 0; k < 3; k++) CHECK(shapes[i](INT(k)), INT(want(i, k)));\n\
         __mimoid_collect_cycles();\n\
         CHECK(__mimoid_heap_in_use(), before);\n\
         }}\n\
         return 0;\n\
         }}\n"
    );
    let js = format!(
        "{SHAPE_TABLE_JS}for (let i = 0; i < 9; i++) {{\n\
         shapes[i](INT(1));\n\
         collect();\n\
         const before = inUse();\n\
         for (let k = 0; k < 3; k++) check(shapes[i](INT(k)), want(i, k));\n\
         collect();\n\
         check(inUse(), before);\n\
         }}\n"
    );
    run_drivers(SHAPES, &SHAPE_NAMES, &[Start::Default], &driver, &js);
}

#[test]
fn adr0209_i2_escaped_parts_stay_alive() {
    let src = r#"module Main (rest, element, loop) where

rest :: Int -> [Int]
rest k = let xs = k : (k + 1) : xs in tail xs

table :: Int -> [Int]
table k = xs
  where
    xs = [if i == 0 then k else xs !! (i - 1) + 1 | i <- [0 .. 9]]
{-# NOINLINE table #-}

-- An element that is evaluated only after the table is gone.
element :: Int -> Maybe Int
element k = case drop 5 (table k) of { (e : _) -> Just e; [] -> Nothing }

keep :: Int -> [(Maybe Int, [Int])] -> [(Maybe Int, [Int])]
keep 0 acc = acc
keep k acc = let { p = element k; t = rest k } in p `seq` t `seq` keep (k - 1) ((p, t) : take 10 acc)

val :: (Maybe Int, [Int]) -> Int
val (Just e, t) = e + sum (take 5 t)
val (Nothing, _) = 0

loop :: Int -> Int
loop n = sum (map val (keep n []))
"#;
    // `loop` keeps the pairs of k = 1..11: (k + 5) + (5 * k + 3) each.
    let driver = "int main(void) {\n\
         CHECK(loop(INT(40)), INT(6 * 66 + 8 * 11));\n\
         __mimoid_collect_cycles();\n\
         int64_t before = __mimoid_heap_in_use();\n\
         int64_t (*const parts[])(int64_t) = {rest, element};\n\
         for (int i = 0; i < 2; i++) {\n\
         int64_t part = parts[i](INT(5));\n\
         int64_t held = __mimoid_heap_in_use();\n\
         __mimoid_collect_cycles();\n\
         int64_t kept = __mimoid_heap_in_use();\n\
         if (kept <= before || kept > held) { printf(\"%d: %lld of %lld\\n\", i, (long long)kept, (long long)held); return 1; }\n\
         __mimoid_drop(part);\n\
         __mimoid_collect_cycles();\n\
         CHECK(__mimoid_heap_in_use(), before);\n\
         }\n\
         return 0;\n\
         }\n";
    run_drivers(
        src,
        &["rest", "element", "loop"],
        &[Start::Default, Start::Always],
        driver,
        "check(e.loop(INT(40)), INT(6 * 66 + 8 * 11));\n\
         collect();\n\
         const before = inUse();\n\
         for (const f of [e.rest, e.element]) {\n\
         const part = f(INT(5));\n\
         const held = inUse();\n\
         collect();\n\
         const kept = inUse();\n\
         if (kept <= before || kept > held) throw new Error(`${kept} of ${held}`);\n\
         e.__mimoid_drop(part);\n\
         collect();\n\
         check(inUse(), before);\n\
         }\n",
    );
}

#[test]
fn adr0209_i6_collection_starts_at_the_thresholds() {
    let src = r#"module Main (make, large) where

one :: Int -> Int
one k = let xs = k : xs in head (tail xs)
{-# NOINLINE one #-}

make :: Int -> Int
make n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = let t = s + one k in t `seq` go (k - 1) t

pair :: [Int] -> Int -> Int
pair big k = let xs = (k, big) : xs in case head (drop 2 xs) of (a, b) -> a + head b
{-# NOINLINE pair #-}

large :: Int -> Int
large n = sum big `seq` go n 0
  where
    big = [1 .. 50000]
    go :: Int -> Int -> Int
    go 0 s = s + length big
    go k s = let t = s + pair big k in t `seq` go (k - 1) t
"#;
    // 50,000 cells with two fields stay alive, so the second collection waits for 37,500
    // candidates or for twice the bytes.
    let driver = "int main(void) {\n\
         CHECK(make(INT(255)), INT(255 * 128));\n\
         CHECK(COLLECTIONS, 0);\n\
         CHECK(make(INT(1)), INT(1));\n\
         CHECK(COLLECTIONS, 1);\n\
         CHECK(make(INT(1000)), INT(500 * 1001));\n\
         CHECK(COLLECTIONS, 4);\n\
         __mimoid_reset_heap();\n\
         uint64_t before = COLLECTIONS;\n\
         CHECK(large(INT(10000)), INT(5000LL * 10001 + 10000 + 50000));\n\
         if (COLLECTIONS - before < 1 || COLLECTIONS - before > 2) { printf(\"%llu\\n\", (unsigned long long)(COLLECTIONS - before)); return 1; }\n\
         return 0;\n\
         }\n";
    let js = "check(e.make(INT(255)), INT(255 * 128));\n\
         check(collections(), 0);\n\
         check(e.make(INT(1)), INT(1));\n\
         check(collections(), 1);\n\
         check(e.make(INT(1000)), INT(500 * 1001));\n\
         check(collections(), 4);\n\
         e.__mimoid_reset_heap();\n\
         const before = collections();\n\
         check(e.large(INT(10000)), INT(5000 * 10001 + 10000 + 50000));\n\
         const n = collections() - before;\n\
         if (n < 1 || n > 2) throw new Error(`${n} collections`);\n";
    run_drivers(src, &["make", "large"], &[Start::Default], driver, js);
}

#[test]
fn adr0209_i7_deep_cycles_use_constant_stack() {
    let src = r#"module Main (deep) where

deep :: Int -> Int
deep n = let xs = build n xs in len xs 0

build :: Int -> [Int] -> [Int]
build 0 _ = [0]
build n r = n : rest n r

rest :: Int -> [Int] -> [Int]
rest n r = if n < 0 then r else build (n - 1) r

len :: [Int] -> Int -> Int
len [] a = a
len (_ : t) a = let b = a + 1 in b `seq` len t b
"#;
    let driver = "static int64_t result = -1, used = -1;\n\
         static void *run(void *arg) {\n\
         (void)arg;\n\
         result = deep(INT(1000000));\n\
         __mimoid_collect_cycles();\n\
         used = __mimoid_heap_in_use();\n\
         return 0;\n\
         }\n\
         int main(void) {\n\
         pthread_t t;\n\
         pthread_attr_t attr;\n\
         pthread_attr_init(&attr);\n\
         pthread_attr_setstacksize(&attr, 128 << 10);\n\
         if (pthread_create(&t, &attr, run, 0)) return 2;\n\
         pthread_join(t, 0);\n\
         CHECK(result, INT(1000001));\n\
         CHECK(used, 0);\n\
         return 0;\n\
         }\n";
    let js = "check(e.deep(INT(1000000)), INT(1000001));\ncollect();\ncheck(inUse(), 0n);\n";
    run_drivers(src, &["deep"], &[Start::Default], driver, js);
}

#[test]
fn adr0209_i9_collect_at_every_start_point() {
    let src = r#"module Main (reuse, nest) where

mk :: Int -> [Int]
mk k = let xs = k : xs in xs
{-# NOINLINE mk #-}

len :: [Int] -> Int -> Int
len [] a = a
len (_ : t) a = let b = a + 1 in b `seq` len t b

-- Takes a candidate apart and builds a cell of the same size, with new candidates between.
again :: Int -> [Int] -> [Int]
again k ys = case ys of
  (x : r) -> (x + sum (take 3 (mk (k + 1)))) : r
  [] -> []
{-# NOINLINE again #-}

reuse :: Int -> Int
reuse n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = case again k (mk k) of
      (a : b : _) -> let t = s + a * 1000 + b in t `seq` go (k - 1) t
      _ -> -1

pair :: Int -> [Int]
pair k = let xs = k : (k + 1) : xs in xs
{-# NOINLINE pair #-}

-- `outer` waits, half evaluated, while `inner` makes candidates.
inner :: [Int] -> Int -> [Int]
inner ys k = zs
  where
    zs = head ys : ws
    ws = (k + sum (take 3 (pair k))) : zs
{-# NOINLINE inner #-}

outer :: [Int] -> Int -> [Int]
outer ys k = if k < 0 then ys else inner ys k
{-# NOINLINE outer #-}

nested :: Int -> Int
nested k = sum (take 5 p) + sum (take 3 o) + sum (take 3 ys)
  where
    ys = pair k
    o = outer ys k
    p = outer o (k + 1)
{-# NOINLINE nested #-}

nest :: Int -> Int
nest n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = let t = s + nested k in t `seq` go (k - 1) t
"#;
    // reuse: (k + 3 * (k + 1)) * 1000 + k, and nested: 20 * k + 12, for k = 1..100.
    let driver = "int main(void) {\n\
         /* The first calls evaluate top-level values, which stay. */\n\
         reuse(INT(3));\n\
         nest(INT(3));\n\
         __mimoid_collect_cycles();\n\
         int64_t before = __mimoid_heap_in_use();\n\
         CHECK(reuse(INT(100)), INT(4001LL * 5050 + 3000 * 100));\n\
         CHECK(nest(INT(100)), INT(20LL * 5050 + 12 * 100));\n\
         __mimoid_collect_cycles();\n\
         CHECK(__mimoid_heap_in_use(), before);\n\
         return 0;\n\
         }\n";
    run_drivers(
        src,
        &["reuse", "nest"],
        &[Start::Default, Start::Always],
        driver,
        "e.reuse(INT(3));\n\
         e.nest(INT(3));\n\
         collect();\n\
         const before = inUse();\n\
         check(e.reuse(INT(100)), INT(4001 * 5050 + 3000 * 100));\n\
         check(e.nest(INT(100)), INT(20 * 5050 + 12 * 100));\n\
         collect();\n\
         check(inUse(), before);\n",
    );
}

/// `x = h xs` is an ordinary thunk that evaluates to the cell of `xs`, so the ordinary cells
/// `w -> x -> w` keep a cycle when the only candidate, `xs`, dies.
#[test]
fn adr0209_i10_cycles_outlive_their_candidate() {
    let src = r#"module Main (outlive) where

g :: Int -> [Int] -> [Int]
g k ys = k : h ys
{-# NOINLINE g #-}

h :: [Int] -> [Int]
h ys = case ys of { (a : _) -> if a < 0 then [] else ys; [] -> [] }
{-# NOINLINE h #-}

mk :: Int -> [Int]
mk k = let xs = g k xs in case xs of
  (a : t) -> case t of { (b : u) -> if a + b < 0 then [] else u; [] -> [] }
  [] -> []
{-# NOINLINE mk #-}

burn :: Int -> Int -> Int
burn 0 s = s
burn n s = let { ys = n : ys; t = s + head (tail ys) } in t `seq` burn (n - 1) t
{-# NOINLINE burn #-}

outlive :: Int -> Int
outlive n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = case mk k of
      r@(a : _) -> let b = burn 300 0 in b `seq` (case r of
        (c : _) -> let t = s + a + c + b in t `seq` go (k - 1) t
        [] -> 0)
      [] -> 0
"#;
    let driver = "int main(void) {\n\
         CHECK(outlive(INT(20)), INT(420 + 20 * 45150));\n\
         __mimoid_collect_cycles();\n\
         CHECK(__mimoid_heap_in_use(), 0);\n\
         return 0;\n\
         }\n";
    let js = "check(e.outlive(INT(20)), INT(420 + 20 * 45150));\ncollect();\ncheck(inUse(), 0n);\n";
    let starts = [Start::Default, Start::Always];
    run_drivers(src, &["outlive"], &starts, driver, js);
}

const TABLES: &str = r#"

data Tree = Leaf Int | Fork Tree Tree

build :: (Int -> Int) -> Int -> Int -> Tree
build f lo hi
  | lo == hi = Leaf (f lo)
  | otherwise = let mid = (lo + hi) `div` 2 in Fork (build f lo mid) (build f (mid + 1) hi)

at :: Tree -> Int -> Int -> Int -> Int
at (Leaf v) _ _ _ = v
at (Fork l r) lo hi i =
  let mid = (lo + hi) `div` 2 in if i <= mid then at l lo mid i else at r (mid + 1) hi i

table :: Int -> Tree
table k = t
  where
    t = build (\i -> if i == 0 then k else at t 0 99 (i - 1) + 1) 0 99
{-# NOINLINE table #-}

tables :: Int -> Int
tables n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 s = s
    go k s = let t = s + at (table k) 0 99 3 in t `seq` go (k - 1) t
"#;

/// The arrays of ADR 0205 join this test once they exist.
#[test]
fn adr0209_a1_self_referring_tables() {
    // On Linux, `ru_maxrss` starts at the size of the process that ran the driver.
    let driver = "int main(void) {\n\
         CHECK(tables(INT(20000)), INT(10000LL * 20001 + 60000));\n\
         long long kib = -1;\n\
         #ifdef __linux__\n\
         char line[256];\n\
         FILE *f = fopen(\"/proc/self/status\", \"r\");\n\
         while (f && fgets(line, sizeof line, f)) sscanf(line, \"VmHWM: %lld\", &kib);\n\
         #else\n\
         struct rusage r;\n\
         getrusage(RUSAGE_SELF, &r);\n\
         kib = r.ru_maxrss / 1024;\n\
         #endif\n\
         if (kib < 0 || kib > 10 * 1000 * 1000 / 1024) { printf(\"%lld KiB\\n\", kib); return 1; }\n\
         return 0;\n\
         }\n";
    let js = "check(e.tables(INT(20000)), INT(10000 * 20001 + 60000));\n\
         check(e.memory.buffer.byteLength <= 10 * 1000 * 1000, true);\n";
    let src = format!("module Main (tables) where\n{TABLES}");
    run_drivers(&src, &["tables"], &[Start::Default], driver, js);
}

/// The other tests run libraries; an executable reclaims cycles as well.
#[test]
fn adr0209_a6_wasi_executables_reclaim_cycles() {
    let src = format!(
        "module Main (main) where\n{TABLES}\n\
         main :: IO ()\n\
         main = if tables 5000 == 2500 * 5001 + 15000 then return () else error \"wrong\"\n"
    );
    let program = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    for start in [Start::Default, Start::After(1)] {
        let opts = CompileOptions {
            emit: EmitKind::Exe,
            ..options(TargetTriple::Wasm32Wasip1, start)
        };
        let exe = compile_frontend_core(&program[0], &opts).expect("compile wasm");
        // What `_start` calls, without the exit after it.
        let js = "e.mimoid_entry();\n\
             if (collections() < 5) throw new Error(`${collections()} collections`);\n\
             check(e.memory.buffer.byteLength <= 10 * 1000 * 1000, true);\n";
        run_node(&exe.artifact, js, &format!("{start:?}"));
    }
}

/// Cycles through mutable cells and arrays, and mutable cells that are not on a cycle.
const MUTABLE: &str = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main (knot, pair, ring, order, kept, free) where
import Control.Monad.ST
import Data.IORef
import Data.STRef
import GHC.Exts
import System.IO.Unsafe (unsafePerformIO)

data N = N Int (IORef [N])
data S s = Nil | S Int (STRef s (S s))

-- A cell that holds itself.
knot :: Int -> Int
knot k = unsafePerformIO (do
  r <- newIORef []
  writeIORef r [N k r]
  ns <- readIORef r
  case ns of
    (N v _ : _) -> return v
    [] -> return 0)
{-# NOINLINE knot #-}

-- Two cells that hold each other.
pair :: Int -> Int
pair k = runST (do
  a <- newSTRef Nil
  b <- newSTRef (S k a)
  writeSTRef a (S (k + 1) b)
  x <- readSTRef a
  case x of
    Nil -> return 0
    S v c -> do
      y <- readSTRef c
      case y of
        Nil -> return 0
        S w _ -> return (v * 10 + w))
{-# NOINLINE pair #-}

data A = A Int (MutableArray# RealWorld A)

-- An array whose elements hold the array.
ring :: Int -> Int
ring (I# k) = case newArray# 5# (error "unset") realWorld# of
  (# s, a #) -> case fill a 0# s of
    s1 -> case readArray# a 4# s1 of
      (# s2, A v b #) -> case readArray# b 1# s2 of
        (# _, A w _ #) -> v * 100 + w
  where
    fill a 5# s = s
    fill a i s = fill a (i +# 1#) (writeArray# a i (A (I# (k +# i)) a) s)
{-# NOINLINE ring #-}

cells :: Int -> IO [IORef [N]]
cells 0 = return []
cells k = do
  r <- newIORef []
  writeIORef r (if even k then [N k r] else [])
  rs <- cells (k - 1)
  return (r : rs)

value :: IORef [N] -> IO Int
value r = do
  ns <- readIORef r
  case ns of
    (N v _ : _) -> return v
    [] -> return 1

every :: Int -> [a] -> [a]
every n xs = case drop (n - 1) xs of
  [] -> []
  (y : ys) -> y : every n ys

-- Cells die in another order than the one in which they were made, some at once and some with
-- their cycle.
order :: Int -> Int
order k = unsafePerformIO (do
  rs <- cells 40
  let ts = every 3 rs
  us <- cells 7
  vs <- mapM value (reverse ts ++ us)
  return (k + sum vs))
{-# NOINLINE order #-}

-- The cells stay in use while other cycles are made.
kept :: Int -> Int
kept k = unsafePerformIO (do
  rs <- cells 6
  let go :: Int -> Int -> Int
      go 0 s = s
      go i s = let t = s + knot i in t `seq` go (i - 1) t
  modifyIORef (head rs) (N 100 (head rs) :)
  let b = go 600 0
  vs <- b `seq` mapM value rs
  return (k + b + sum vs))
{-# NOINLINE kept #-}

-- No cycle: everything is freed at once.
free :: Int -> Int
free k = runST (do
  r <- newSTRef [k]
  modifySTRef r (k + 1 :)
  xs <- readSTRef r
  q <- newSTRef r
  p <- readSTRef q
  ys <- readSTRef p
  return (sum xs + length ys))
{-# NOINLINE free #-}
"#;

const MUTABLE_NAMES: [&str; 6] = ["knot", "pair", "ring", "order", "kept", "free"];

/// The results for `k`. `order`: every third of the cells 40 to 1, and 7 to 1, where an odd cell
/// counts 1. `kept`: 600 knots, and the cells 6 to 1 with 100 in place of 6.
const MUTABLE_WANT: &str = "k, (k + 1) * 10 + k, (k + 4) * 100 + k + 1, k + 162, k + 180409, \
                            2 * k + 3";

#[test]
fn adr0209_i3_cycles_through_mutable_cells_are_reclaimed() {
    let driver = format!(
        "typedef int64_t (*shape)(int64_t);\n\
         static const shape shapes[] = {{{names}}};\n\
         int main(void) {{\n\
         for (int i = 0; i < 6; i++) {{\n\
         shapes[i](INT(1));\n\
         __mimoid_collect_cycles();\n\
         int64_t before = __mimoid_heap_in_use();\n\
         for (int64_t k = 0; k < 3; k++) {{\n\
         const int64_t want[] = {{{MUTABLE_WANT}}};\n\
         CHECK(shapes[i](INT(k)), INT(want[i]));\n\
         }}\n\
         if (i < 5) __mimoid_collect_cycles();\n\
         CHECK(__mimoid_heap_in_use(), before);\n\
         }}\n\
         return 0;\n\
         }}\n",
        names = MUTABLE_NAMES.join(", ")
    );
    let js = format!(
        "const shapes = [{names}];\n\
         for (let i = 0; i < 6; i++) {{\n\
         shapes[i](INT(1));\n\
         collect();\n\
         const before = inUse();\n\
         for (let k = 0; k < 3; k++) check(shapes[i](INT(k)), INT([{MUTABLE_WANT}][i]));\n\
         if (i < 5) collect();\n\
         check(inUse(), before);\n\
         }}\n",
        names = MUTABLE_NAMES.map(|n| format!("e.{n}")).join(", ")
    );
    let starts = [Start::Default, Start::After(1), Start::Always];
    run_drivers(MUTABLE, &MUTABLE_NAMES, &starts, &driver, &js);
}
