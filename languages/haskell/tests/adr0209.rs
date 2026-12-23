//! ADR 0209: values that refer to themselves are reclaimed once nothing uses them.
//!
//! The expected results are those of GHC 9.14.1. Each test links a library with a driver in C,
//! because only the outputs that release values reclaim cycles.

use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::compile_program_with_exports;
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

/// Links `driver` with a library that exports `exports` of `src`, all `Int -> Int`, and runs it.
fn run_driver(src: &str, exports: &[&str], starts: &[Start], driver: &str) {
    let Some(target) = host_target() else {
        return;
    };
    let names: Vec<String> = exports.iter().map(|&e| e.to_owned()).collect();
    let mods = compile_program_with_exports(&[SourceText::utf8("Main.hs", src)], &names)
        .expect("compile Haskell");
    for &start in starts {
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
        let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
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
    run_driver(SHAPES, &SHAPE_NAMES, &starts, &driver);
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
    run_driver(SHAPES, &SHAPE_NAMES, &[Start::Default], &driver);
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
    run_driver(
        src,
        &["rest", "element", "loop"],
        &[Start::Default, Start::Always],
        driver,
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
    run_driver(src, &["make", "large"], &[Start::Default], driver);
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
    run_driver(src, &["deep"], &[Start::Default], driver);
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
    run_driver(
        src,
        &["reuse", "nest"],
        &[Start::Default, Start::Always],
        driver,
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
    run_driver(src, &["outlive"], &[Start::Default, Start::Always], driver);
}

/// ADR 0252 prototype: a body that took the captures out of its thunk, or opened its closure,
/// runs while a collection starts, and what it took is part of a cycle.
#[test]
fn adr0209_i3_cycles_of_thunks_without_captures() {
    let src = r#"module Main (grown, failed, opened, stored) where

import Control.Exception
import System.IO.Unsafe (unsafePerformIO)

burn :: Int -> Int -> Int
burn 0 s = s
burn n s = let { ys = n : ys; t = s + head (tail ys) } in t `seq` burn (n - 1) t
{-# NOINLINE burn #-}

-- The thunk of the tail has `xs` as a capture, and makes candidates while it runs.
grow :: Int -> [Int] -> [Int]
grow k ys = case burn 5 k of b -> (b + head ys) : ys
{-# NOINLINE grow #-}

grown :: Int -> Int
grown k = let xs = k : grow k xs in sum (take 6 xs)

-- The tail fails, is caught, and fails again with the same exception.
fall :: Int -> [Int] -> [Int]
fall k ys = if burn 5 k > 0 then throw (ErrorCall (show (k + head ys))) else ys
{-# NOINLINE fall #-}

failed :: Int -> Int
failed k = unsafePerformIO (do { a <- go; b <- go; return (a * 1000 + b) })
  where
    xs = k : fall k xs
    go = do
      r <- try (evaluate (length (take 3 xs)))
      return (case r of { Left (ErrorCall m) -> length m; Right v -> negate v })

data Fun = Fun (Int -> Int -> Int)

call :: Fun -> Int -> Int -> Int
call (Fun g) = g
{-# NOINLINE call #-}

-- A closure that captures the table that holds it, once shared and once not.
opened :: Int -> Int
opened k = call (head fs) 4 1 + call (fs !! 1) 3 2
  where
    fs =
      [ Fun (\n a -> if n <= 0 then k + a else burn 2 0 `seq` call (fs !! 1) (n - 1) (a + n)),
        Fun (\n a -> if n <= 0 then k - a else burn 2 0 `seq` call (head fs) (n - 1) (a * 2))
      ]

-- The values leave the cycle, which dies before they are evaluated.
part :: Int -> [Int]
part k = let xs = k : map (+ 1) (take 4 xs) in tail xs
{-# NOINLINE part #-}

stored :: Int -> Int
stored k = let p = part k in burn 5 0 `seq` (sum p + length p)
"#;
    // opened: 4 1 -> 3 5 -> 2 10 -> 1 12 -> 0 24 -> k + 24, and 3 2 -> 2 4 -> 1 6 -> 0 12 -> k + 12.
    let driver = "static int64_t digits(int64_t n) { int64_t d = 1; while (n > 9) { n /= 10; d++; } return d; }\n\
         int main(void) {\n\
         int64_t (*const forms[])(int64_t) = {grown, failed, opened, stored};\n\
         for (int i = 0; i < 4; i++) {\n\
         forms[i](INT(1));\n\
         __mimoid_collect_cycles();\n\
         int64_t before = __mimoid_heap_in_use();\n\
         for (int64_t k = 1; k < 9; k++) {\n\
         int64_t b = 15 + k;\n\
         int64_t want = i == 0 ? 3 * k + 3 * (b + k) : i == 1 ? 1001 * digits(2 * k) : i == 2 ? 2 * k + 36 : 4 * k + 10 + 4;\n\
         CHECK(forms[i](INT(k)), INT(want));\n\
         }\n\
         __mimoid_collect_cycles();\n\
         CHECK(__mimoid_heap_in_use(), before);\n\
         }\n\
         return 0;\n\
         }\n";
    run_driver(
        src,
        &["grown", "failed", "opened", "stored"],
        &[Start::Default, Start::After(1), Start::Always],
        driver,
    );
}

/// The arrays of ADR 0205 join this test once they exist.
#[test]
fn adr0209_a1_self_referring_tables() {
    let src = r#"module Main (tables) where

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
    run_driver(src, &["tables"], &[Start::Default], driver);
}
