//! ADR 0187: local functions are called directly, and tail recursion uses no stack.
//!
//! The expected results are those of GHC 9.14.1.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, DEFAULT_RUN_STACK_BYTES, EmitKind, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe_with_options};
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, run_wasm_on_main_thread};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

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
    let dir = std::env::temp_dir().join(format!("mimoid_adr0187_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn compile(src: &str) -> FrontendCoreModule {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

fn assert_prints(out: &Output, want: &str, what: &str) {
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout == want,
        "{what}: status={:?}\nstdout={stdout}\nwant={want}\nstderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Runs `src` natively on a stack of 256 KiB, without the large run stack of ADR 0182, and
/// under Node.js on its default stack.
fn assert_prints_on_small_stack(src: &str, want: &str, tag: &str) {
    let program = compile(src);
    let wasm = compile_frontend_core(
        &program,
        &CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            ..CompileOptions::default()
        },
    )
    .expect("compile wasm");
    assert_prints(
        &run_wasm_on_main_thread(&wasm.artifact, &[]),
        want,
        "Node.js",
    );
    let Some(target) = host_target() else {
        return;
    };
    let dir = temp_dir(tag);
    let exe = dir.join("prog");
    let opts = CompileOptions {
        target,
        run_stack_bytes: 0,
        ..CompileOptions::default()
    };
    compile_to_host_native_exe_with_options(&program, &opts, &exe).expect("compile native");
    let out = Command::new("sh")
        .args(["-c", "ulimit -s 256 && exec \"$0\""])
        .arg(&exe)
        .output()
        .expect("run native");
    let _ = fs::remove_dir_all(&dir);
    assert_prints(&out, want, "native");
}

const LOOPS: &str = r#"module Main where

count :: Int -> Int -> Int
count start n = go n start
  where
    go 0 acc = acc
    go i acc = acc `seq` go (i - 1) (acc + 1)

strict :: Int -> Int
strict n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 !acc = acc
    go i !acc = go (i - 1) (acc + 1)

evens :: Int -> Bool
evens n = isEven n
  where
    isEven 0 = True
    isEven k = isOdd (k - 1)
    isOdd 0 = False
    isOdd k = isEven (k - 1)

nineMutual :: Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int
nineMutual a b c d e f g n = ping n 0
  where
    ping 0 !acc = acc
    ping k !acc = pong (k - 1) (acc + a + b + c + d)
    pong 0 !acc = acc
    pong k !acc = ping (k - 1) (acc + e + f + g)

nineSelf :: Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int
nineSelf a b c d e f g n = go n 0
  where
    go 0 !acc = acc
    go k !acc = go (k - 1) (acc + a + b + c + d + e + f + g)

main :: IO ()
main = do
  print (count 5 0, count 5 1000000)
  print (strict 1000000)
  print (evens 1000000)
  print (nineMutual 1 2 3 4 5 6 7 1000000)
  print (nineSelf 1 2 3 4 5 6 7 1000000)
"#;

#[test]
fn adr0187_i1_local_tail_recursion_uses_constant_stack() {
    let want = "(5,1000005)\n1000000\nTrue\n14000000\n28000000\n";
    assert_prints_on_small_stack(LOOPS, want, "loops");
}

const TEXT_FOLD: &str = r#"module Main where

import qualified Data.Text as T

main :: IO ()
main = do
  print (T.foldl' (\n _ -> n + 1) (0 :: Int) (T.replicate 280000 (T.pack "x")))
"#;

#[test]
fn adr0187_i1_text_foldl_on_long_text() {
    assert_prints_on_small_stack(TEXT_FOLD, "280000\n", "text");
}

const SHAPES: &str = r#"module Main where

import qualified Data.Text as T

count :: Int -> Int
count m = go m 7
  where
    go 0 acc = acc
    go i acc = go (i - 1) (acc + 1)

noCapture :: Int -> Int
noCapture n = double n + double 1
  where double x = x * 2

evens :: Int -> Bool
evens n = isEven n
  where
    isEven 0 = True
    isEven k = isOdd (k - 1)
    isOdd 0 = False
    isOdd k = isEven (k - 1)

three :: Int -> Int -> Int -> Int -> Int
three p q r n = f n 0
  where
    f 0 acc = acc + p
    f k acc = g (k - 1) (acc + p)
    g 0 acc = acc + q
    g k acc = h (k - 1) (acc + q)
    h 0 acc = acc + r
    h k acc = f (k - 1) (acc + r)

indirect :: Int -> Int -> Int
indirect n z = f z
  where
    g y = y + n
    f x = g (x + 1)

nineMutual :: Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int
nineMutual a b c d e f g n = ping n 0
  where
    ping 0 !acc = acc
    ping k !acc = pong (k - 1) (acc + a + b + c + d)
    pong 0 !acc = acc
    pong k !acc = ping (k - 1) (acc + e + f + g)

nineSelf :: Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int -> Int
nineSelf a b c d e f g n = go n 0
  where
    go 0 !acc = acc
    go k !acc = go (k - 1) (acc + a + b + c + d + e + f + g)

partial :: Int -> [Int] -> [Int]
partial n xs = map (add 10) xs
  where add a b = a + b + n

itself :: Int -> [Int] -> [[Int]]
itself d xs = go d xs
  where
    go 0 ys = [ys]
    go k ys = concat (map (go (k - 1)) [ys, map (+ d) ys])

asValue :: Int -> Int
asValue n = twice inc 3 + inc 1
  where
    twice f x = f (f x)
    inc x = x + n

extraArgs :: Int -> Int
extraArgs n = pick True 3 4 + pick False 3 4
  where
    pick True x = \y -> x + y + n
    pick False x = subtract (x * n)

unusedError :: Int -> Int
unusedError n = go n 0
  where
    boom = error "forced" :: Int
    go 0 acc = acc
    go k acc = if k < 0 then boom else go (k - 1) (acc + 1)

unusedArg :: Int -> Int
unusedArg n = konst n (error "forced")
  where konst a _ = a

lazyAcc :: Int -> Int
lazyAcc n = go n 0
  where
    go :: Int -> Int -> Int
    go 0 acc = acc
    go k acc = go (k - 1) (acc + k)

nested :: Int -> Int -> Int
nested a n = outer n 0
  where
    outer 0 acc = acc
    outer k acc = outer (k - 1) (inner k acc)
      where
        inner 0 s = s + a
        inner j s = inner (j - 1) (s + k + a)

nestedValue :: Int -> [Int] -> [Int]
nestedValue a = go
  where
    go [] = []
    go (x : xs) = map (\y -> inner x y) (go xs) ++ map (inner x) [a]
      where inner p q = p * q + length (go [])

constrained :: (Show a, Show b) => a -> b -> String
constrained x y = wrap (show x) ++ wrap (show y) ++ both x
  where
    wrap s = "<" ++ s ++ ">"
    both z = show z ++ show y

knot :: Int -> [Int]
knot n = take 5 xs
  where
    xs = n : map step xs
    step x = x + head xs

letFns :: Int -> Int
letFns n =
  let f 0 = n
      f k = f (k - 1) + 1
      x = f 3
      g y = x + y
   in g (f 2)

doLet :: Int -> IO ()
doLet n = do
  let loop 0 = return ()
      loop k = putStr (show (k + n) ++ " ") >> loop (k - 1)
  loop 3
  let done s = putStrLn (s ++ "!")
  done "end"

op :: Int -> Int
op n = 1 <+> 2 <+> 3
  where a <+> b = a * n + b

churn :: Int -> Int
churn n = go n (\x -> x)
  where
    go 0 k = k 0
    go i k = go (i - 1) (\x -> k (x + 1))

main :: IO ()
main = do
  print (count 0, count 1, count 1000000)
  print (noCapture 5)
  print (evens 1000000, evens 7)
  print [three 1 20 300 k | k <- [0 .. 7]]
  print (indirect 5 6)
  print (nineMutual 1 2 3 4 5 6 7 1000000, nineSelf 1 2 3 4 5 6 7 1000000)
  print (partial 1 [1, 2, 3], itself 2 [1, 5])
  print (asValue 4, extraArgs 2)
  print (unusedError 5, unusedArg 3, lazyAcc 1000)
  print (nested 2 20, nestedValue 3 [1, 2, 3])
  putStrLn (constrained 'c' (3 :: Int))
  print (knot 2, letFns 10)
  doLet 5
  print (op 10, churn 1000)
  print (T.foldl' (\n _ -> n + 1) (0 :: Int) (T.replicate 280000 (T.pack "x")))
"#;

const SHAPES_OUTPUT: &str = r#"(7,8,1000007)
12
(True,False)
[1,21,321,322,342,642,643,663]
12
(14000000,28000000)
([12,13,14],[[1,5],[3,7],[3,7],[5,9]])
(16,7)
(5,3,500500)
(3330,[18,6,3])
<'c'><3>'c'3
([2,4,6,8,10],25)
8 7 6 end!
(123,1000)
280000
"#;

#[test]
fn adr0187_i2_local_functions_match_closures() {
    assert_e2e_wasm_and_native(&[compile(SHAPES)], SHAPES_OUTPUT);
}

const LAZY: &str = r#"module Main where

captured :: Int -> Int
captured n = go n 0
  where
    boom = error "forced" :: Int
    go 0 acc = acc
    go k acc = if k < 0 then boom else go (k - 1) (acc + 1)

argument :: Int -> Int
argument n = first n (error "forced")
  where first a _ = a + n

through :: Int -> Int -> Int
through n unused = f n
  where
    f x = if x > 0 then x else g x
    g y = y + unused

accumulated :: Int -> Int
accumulated n = go n (error "forced")
  where
    go 0 _ = 0
    go 1 _ = go 0 (error "forced")
    go k acc = go (k - 1) (acc + k)

main :: IO ()
main = do
  print (captured 5, argument 3)
  print (through 4 (error "forced"), accumulated 1000)
"#;

#[test]
fn adr0187_i3_captures_are_not_forced() {
    assert_e2e_wasm_and_native(&[compile(LAZY)], "(5,6)\n(4,0)\n");
}

const HEAP: &str = r#"module Main (run) where

run :: Int -> Int
run n = go n 0 + evens n + sum (map (add 1) [1, n]) + nested n
  where
    go 0 acc = acc
    go k acc = go (k - 1) (acc + n)
    evens 0 = 1
    evens k = odds (k - 1)
    odds 0 = 0
    odds k = evens (k - 1)
    add a b = a + b + n
    nested 0 = 0
    nested k = length (map inner [k, n]) + inner k
      where inner x = if x > n then nested (k - 1) else x + k
"#;

/// Drops the result of each call and checks that no call after the first leaves more on the
/// heap. The first call evaluates the instance dictionaries, which stay (ADR 0220).
const HEAP_DRIVER: &str = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t);
extern int64_t run(int64_t);
int main(void) {
    long long kept = 0;
    for (int i = 0; i < 20; i++) {
        __mimoid_drop(run(((int64_t)i << 1) | 1));
        long long used = (long long)__mimoid_heap_in_use();
        if (i == 0) kept = used;
        if (used != kept) {
            printf("call %d left %lld bytes, not %lld\n", i, used, kept);
            return 1;
        }
    }
    puts("ok");
    return 0;
}
"#;

#[test]
fn adr0187_i4_lifted_functions_leave_no_heap() {
    let Some(target) = host_target() else {
        return;
    };
    let src = SourceText::utf8("Main.hs", HEAP);
    let mods = compile_program_with_exports(&[src], &["run".to_owned()]).expect("compile Haskell");
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        run_stack_bytes: DEFAULT_RUN_STACK_BYTES,
        ..CompileOptions::for_embedding()
    };
    let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
    let dir = temp_dir("heap");
    fs::write(dir.join("libprog.a"), &lib.artifact).expect("write library");
    fs::write(dir.join("driver.c"), HEAP_DRIVER).expect("write driver");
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
    assert_prints(&out, "ok\n", "native");
}
