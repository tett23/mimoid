//! Root ADR 0190: exceptions of Haskell have the types and the messages of GHC.
//!
//! The expected output is that of GHC 9.14.1. GHC 9.10.3 differs only in the messages of a
//! derived `Enum`, which start with `toEnum{C}` instead of `Enum.toEnum{C}`.

use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe_with_options};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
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
    let dir = std::env::temp_dir().join(format!("mimoid_adr0190_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Runs a program of `tests/adr0190` with its modules. The text beside it is the output of
/// GHC 9.14.1 (`-O0`), without the control characters around the name of a method.
fn assert_program(sources: &[(&str, &str)], expected: &str) {
    let files: Vec<SourceText> = sources
        .iter()
        .map(|(path, src)| SourceText::utf8(*path, *src))
        .collect();
    let mods = compile_program(&files).unwrap_or_else(|e| panic!("{e}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)])
        .unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0190_i6_out_of_range_arguments_throw() {
    assert_prints(
        r#"module Main where

import Control.Exception (ErrorCall (..), catch, evaluate)
import Data.Char (chr, digitToInt, intToDigit, ord)
import qualified Data.Map as M
import Data.Maybe (fromJust)

data C = X | Y | Z deriving (Eq, Show, Enum, Bounded)
data One = One deriving (Show, Enum)
newtype I = I Int deriving (Show)

try' :: String -> a -> IO ()
try' name x =
  catch (evaluate x >> putStrLn (name ++ " a value")) (\(ErrorCall m) -> putStrLn (name ++ " " ++ m))

main :: IO ()
main = do
  print (map ord [chr 0, chr 0xD800, chr 0x10FFFF, toEnum 65, succ 'a', pred 'b', succ '\x10FFFE', pred '\1'])
  try' "chr -1" (chr (-1))
  try' "chr big" (chr 0x110000)
  try' "chr min" (chr minBound)
  try' "toEnum -1" (toEnum (-1) :: Char)
  try' "toEnum big" (toEnum 0x110000 :: Char)
  try' "succ" (succ (maxBound :: Char))
  try' "pred" (pred (minBound :: Char))
  try' "unit" (toEnum 1 :: ())
  try' "unit succ" (succ ())
  try' "unit pred" (pred ())
  try' "Bool" (toEnum 2 :: Bool)
  try' "Bool succ" (succ True)
  try' "Bool pred" (pred False)
  try' "Ordering" (toEnum 3 :: Ordering)
  try' "Ordering succ" (succ GT)
  try' "Ordering pred" (pred LT)
  print ((toEnum 0 :: (), succ False, pred True), (succ LT, pred GT), (toEnum 1 :: Bool, toEnum 2 :: Ordering))
  print [toEnum 0 :: C, toEnum 2 :: C, succ X, pred Z]
  try' "C 3" (toEnum 3 :: C)
  try' "C -1" (toEnum (-1) :: C)
  try' "C succ" (succ Z)
  try' "C pred" (pred X)
  try' "One succ" (succ One)
  try' "One 7" (toEnum 7 :: One)
  print (map ord (['\x10FFFD' ..] ++ ['\2', '\1' ..]), [take 3 ['a' ..], ['a', 'c' .. 'g']])
  print ([1, 2] !! 0, [1, 2] !! 1 :: Int)
  try' "!! 2" ([1, 2 :: Int] !! 2)
  try' "!! -1" ([1, 2 :: Int] !! (-1))
  try' "!! [] -1" (([] :: [Int]) !! (-1))
  print (take 3 (map (\i -> [1 ..] !! i) [0, 5, 100]) :: [Int])
  print (map digitToInt "09afAF", map intToDigit [0 .. 15])
  try' "digitToInt" (digitToInt 'z')
  try' "digitToInt'" (digitToInt '\'')
  try' "intToDigit 16" (intToDigit 16)
  try' "intToDigit -1" (intToDigit (-1))
  try' "fromJust" (fromJust (Nothing :: Maybe Int))
  try' "Map.!" (M.fromList [(1 :: Int, 'a')] M.! 2)
  try' "foldr1 Maybe" (foldr1 (+) (Nothing :: Maybe Int))
  try' "foldl1 Maybe" (foldl1 (+) (Nothing :: Maybe Int))
  print (foldr1 (-) (M.fromList [(1 :: Int, 5), (2, 3 :: Int)]), foldl1 (-) (Just (3 :: Int)))
  print (foldr1 (-) [10, 3, 2 :: Int], foldl1 (-) [10, 3, 2 :: Int], foldr1 (-) [7 :: Int])
  try' "foldr1" (foldr1 (+) ([] :: [Int]))
  try' "foldl1" (foldl1 (+) ([] :: [Int]))
  print (take 5 (cycle [1, 2 :: Int]))
  try' "cycle" (cycle ([] :: [Int]))
  print (length [chr (-1), chr 0x110000], fst ('a', succ (maxBound :: Char)))
"#,
        r#"[0,55296,1114111,65,98,97,1114111,0]
chr -1 Prelude.chr: bad argument: (-1)
chr big Prelude.chr: bad argument: 1114112
chr min Prelude.chr: bad argument: (-9223372036854775808)
toEnum -1 Prelude.chr: bad argument: (-1)
toEnum big Prelude.chr: bad argument: 1114112
succ Prelude.Enum.Char.succ: bad argument
pred Prelude.Enum.Char.pred: bad argument
unit Prelude.Enum.().toEnum: bad argument
unit succ Prelude.Enum.().succ: bad argument
unit pred Prelude.Enum.().pred: bad argument
Bool Prelude.Enum.Bool.toEnum: bad argument
Bool succ Prelude.Enum.Bool.succ: bad argument
Bool pred Prelude.Enum.Bool.pred: bad argument
Ordering Prelude.Enum.Ordering.toEnum: bad argument
Ordering succ Prelude.Enum.Ordering.succ: bad argument
Ordering pred Prelude.Enum.Ordering.pred: bad argument
(((),True,False),(EQ,EQ),(True,GT))
[X,Z,Y,Y]
C 3 Enum.toEnum{C}: tag (3) is outside of enumeration's range (0,2)
C -1 Enum.toEnum{C}: tag (-1) is outside of enumeration's range (0,2)
C succ Enum.succ{C}: tried to take `succ' of last tag in enumeration
C pred Enum.pred{C}: tried to take `pred' of first tag in enumeration
One succ Enum.succ{One}: tried to take `succ' of last tag in enumeration
One 7 Enum.toEnum{One}: tag (7) is outside of enumeration's range (0,0)
([1114109,1114110,1114111,2,1,0],["abc","aceg"])
(1,2)
!! 2 Prelude.!!: index too large
!! -1 Prelude.!!: negative index
!! [] -1 Prelude.!!: negative index
[1,6,101]
([0,9,10,15,10,15],"0123456789abcdef")
digitToInt Char.digitToInt: not a digit 'z'
digitToInt' Char.digitToInt: not a digit '\''
intToDigit 16 Char.intToDigit: not a digit 16
intToDigit -1 Char.intToDigit: not a digit -1
fromJust Maybe.fromJust: Nothing
Map.! Map.!: given key is not an element in the map
foldr1 Maybe foldr1: empty structure
foldl1 Maybe foldl1: empty structure
(2,3)
(9,5,7)
foldr1 Prelude.foldr1: empty list
foldl1 Prelude.foldl1: empty list
[1,2,1,2,1]
cycle Prelude.cycle: empty list
(2,'a')
"#,
    );
}

/// The expected output is that of GHC 9.10.3 (`-O0` and `-O1`).
#[test]
fn adr0190_i3_thrown_values_are_caught_unchanged() {
    assert_prints(
        r#"module Main where

import Control.Exception
import Data.Typeable (Typeable)

data One = One Int deriving (Show)
data Many = Many Int String Bool deriving (Show)
data Rec = Rec { code :: Int, note :: String } deriving (Show)
newtype NewInt = NewInt Int deriving (Show)
newtype NewText = NewText String deriving (Show)
data Empty = Empty deriving (Show)
data Pick = P0 | P1 | P2 deriving (Eq, Show)
data Held a = Held a deriving (Show)

instance Exception One
instance Exception Many
instance Exception Rec
instance Exception NewInt
instance Exception NewText
instance Exception Empty
instance Exception Pick
instance (Typeable a, Show a) => Exception (Held a)

-- The same value from `throw` and `throwIO`, caught with `try` and `catch`.
caught :: Exception e => e -> IO ()
caught x = do
  mapM_ tried [evaluate (throw x), throwIO x]
  mapM_ handled [evaluate (throw x), throwIO x]
  where
    tried io = try io >>= either (\e -> print (e `asTypeOf` x)) (\n -> print (n :: Int))
    handled io = (io >>= \n -> print (n :: Int)) `catch` \e -> print (e `asTypeOf` x)

check :: Int -> Int
check n = if n `mod` 7 == 3 then throw (One n) else n * 2

main :: IO ()
main = do
  caught (One 3)
  caught (Many 3 "s" True)
  caught (Rec {code = 3, note = "s"})
  caught (NewInt 3)
  caught (NewText "three")
  caught Empty
  caught P2
  caught (Held (3 :: Int))
  r <- try (evaluate (throw (One 3))) :: IO (Either One Int)
  print (either (\(One k) -> k) id r)
  (evaluate (check 3) `catch` \(One k) -> return (negate k)) >>= print
  evaluate (check 4) >>= print
  s <- try (evaluate (sum (map check [1 .. 5]))) :: IO (Either One Int)
  print s
  c <- try (evaluate (throw (One 4)) `onException` putStrLn "clean") :: IO (Either One Int)
  print c
  n <- (evaluate (throw (One 5)) `catch` \(One k) -> throwIO (One (k + 1))) `catch` \(One k) -> return k
  print n
  f <- evaluate (throw (One 7)) `catch` \e -> return (maybe 0 (\(One k) -> k) (fromException (e :: SomeException)))
  print f
  print (length [throw (One 8), 2 :: Int])
"#,
        r#"One 3
One 3
One 3
One 3
Many 3 "s" True
Many 3 "s" True
Many 3 "s" True
Many 3 "s" True
Rec {code = 3, note = "s"}
Rec {code = 3, note = "s"}
Rec {code = 3, note = "s"}
Rec {code = 3, note = "s"}
NewInt 3
NewInt 3
NewInt 3
NewInt 3
NewText "three"
NewText "three"
NewText "three"
NewText "three"
Empty
Empty
Empty
Empty
P2
P2
P2
P2
Held 3
Held 3
Held 3
Held 3
3
-3
8
Left (One 3)
clean
Left (One 4)
6
7
2
"#,
    );
}

/// Also I2, I3 and I4.
#[test]
fn adr0190_i1_handlers_check_the_type() {
    assert_program(
        &[
            ("Main.hs", include_str!("adr0190/types.hs")),
            ("M.hs", include_str!("adr0190/M.hs")),
            ("N.hs", include_str!("adr0190/N.hs")),
        ],
        include_str!("adr0190/types.txt"),
    );
}

#[test]
fn adr0190_i4_typeable_has_no_instances_of_the_user() {
    for (decls, message) in [
        (
            "data T = T\ninstance Typeable T",
            "the class 'Typeable' does not support instances of the user",
        ),
        (
            "x = typeOf (undefined :: Maybe (forall a. a))",
            "cannot be an argument of a type (ImpredicativeTypes)",
        ),
        (
            "newtype T a = T a deriving Show\ninstance Show a => Exception (T a)",
            "could not deduce 'GHC.Internal.Exception.Typeable",
        ),
    ] {
        let src = format!(
            "import Control.Exception\nimport Data.Typeable\n{decls}\nmain :: IO ()\nmain = return ()\n"
        );
        let error = compile_program(&[SourceText::utf8("Main.hs", &src)])
            .err()
            .unwrap_or_default();
        assert!(error.contains(message), "{decls}\n{error}");
    }
    assert_prints(
        "import Data.Typeable\ndata T = T deriving (Show, Typeable)\nmain = print (T, typeOf T)\n",
        "(T,T)\n",
    );
}

#[test]
fn adr0190_i5_failures_have_the_types_of_ghc() {
    assert_program(
        &[("Main.hs", include_str!("adr0190/failures.hs"))],
        include_str!("adr0190/failures.txt"),
    );
}

/// The library writes out what GHC derives.
#[test]
fn adr0190_i5_types_compare_and_show_as_derived() {
    assert_program(
        &[("Main.hs", include_str!("adr0190/instances.hs"))],
        include_str!("adr0190/instances.txt"),
    );
}

#[test]
fn adr0190_i7_cleanup_runs_once() {
    assert_program(
        &[("Main.hs", include_str!("adr0190/cleanup.hs"))],
        include_str!("adr0190/cleanup.txt"),
    );
}

#[test]
fn adr0190_i8_uncaught_exceptions_set_the_exit_code() {
    if host_target().is_none() {
        return;
    }
    for (action, code, stdout, stderr) in [
        (
            "putStrLn \"a\" >> throwIO (E 3)",
            1,
            "a\n",
            "mimoid: uncaught exception Main.E: E 3\n",
        ),
        ("exitWith (ExitFailure 3)", 3, "", ""),
        ("exitWith (ExitFailure 255)", 255, "", ""),
        ("exitWith (ExitFailure 256)", 255, "", ""),
        ("exitWith (ExitFailure (-1))", 255, "", ""),
        ("putStr \"a\" >> exitSuccess", 0, "a", ""),
        (
            "exitFailure `catch` \\e -> throwIO (e :: ExitCode)",
            1,
            "",
            "",
        ),
        ("die \"no\"", 1, "", "no\n"),
        (
            "throwIO (ErrorCall (error \"nest\"))",
            1,
            "",
            "mimoid: uncaught exception GHC.Internal.Exception.ErrorCall: (exception while showing the message)\n",
        ),
        (
            "throwIO (ErrorCall ('a' : error \"nest\"))",
            1,
            "",
            "mimoid: uncaught exception GHC.Internal.Exception.ErrorCall: (exception while showing the message)\n",
        ),
        (
            "print (head' [])",
            1,
            "",
            "mimoid: uncaught exception GHC.Internal.Exception.PatternMatchFail: Non-exhaustive patterns in function head'\n",
        ),
        (
            "throwIO (Shown \"\")",
            1,
            "",
            "mimoid: uncaught exception Main.Shown: displayed \n",
        ),
        (
            "throwIO (Shown \"\\12354\")",
            1,
            "",
            "mimoid: uncaught exception Main.Shown: displayed \u{3042}\n",
        ),
    ] {
        let out = run(action);
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        assert_eq!(out.status.code(), Some(code), "{action}: {out:?}");
        assert_eq!(text(&out.stdout), stdout, "{action}");
        assert_eq!(text(&out.stderr), stderr, "{action}");
    }
    let out = run("throwIO (ErrorCall (cycle \"ab\"))");
    let prefix = "mimoid: uncaught exception GHC.Internal.Exception.ErrorCall: ";
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stderr.len(), prefix.len() + 65536 + 1);
}

/// Runs a program with the action `main` as a native executable.
fn run(action: &str) -> std::process::Output {
    let src = format!(
        "import Control.Exception\nimport System.Exit\n\n\
         data E = E Int deriving (Show)\ninstance Exception E\n\n\
         newtype Shown = Shown String deriving (Show)\n\
         instance Exception Shown where\n  displayException (Shown s) = \"displayed \" ++ s\n\n\
         head' :: [Int] -> Int\nhead' (x : _) = x\n\n\
         main :: IO ()\nmain = {action}\n"
    );
    let mods = compile_program(&[SourceText::utf8("Main.hs", &src)])
        .unwrap_or_else(|e| panic!("{e}\n{src}"));
    let opts = CompileOptions {
        target: host_target().expect("a native target"),
        ..CompileOptions::default()
    };
    let dir = temp_dir();
    let exe = dir.join("prog");
    compile_to_host_native_exe_with_options(&mods[0], &opts, &exe).expect("compile native");
    let out = Command::new(&exe).output().expect("run");
    let _ = fs::remove_dir_all(&dir);
    out
}

#[test]
fn adr0190_i9_unused_failures_do_not_throw() {
    assert_program(
        &[("Main.hs", include_str!("adr0190/unused.hs"))],
        include_str!("adr0190/unused.txt"),
    );
}

#[test]
fn adr0190_i11_rethrown_values_are_released() {
    let Some(target) = host_target() else {
        return;
    };
    let src = "module Main (rethrow) where\n\
        import Control.Exception\nimport System.IO.Unsafe\n\n\
        data E = E Int [Int] deriving (Show)\ninstance Exception E\n\
        newtype F = F Int deriving (Show)\ninstance Exception F\n\n\
        once :: Int -> IO Int\n\
        once n = (throwIO (E n [1 .. n]) `catch` \\(F k) -> return k)\n\
        \x20 `catch` (\\e@(E _ _) -> throwIO e) `catch` \\(E k _) -> return k\n\n\
        rethrow :: Int -> Int\nrethrow n = unsafePerformIO (go n 0)\n\
        \x20 where\n\
        \x20   go 0 acc = return acc\n\
        \x20   go k acc = once k >>= \\r -> r `seq` go (k - 1) (acc + r)\n";
    let mods =
        compile_program_with_exports(&[SourceText::utf8("Main.hs", src)], &["rethrow".to_owned()])
            .unwrap_or_else(|e| panic!("{e}"));
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
    let dir = temp_dir();
    fs::write(dir.join("libprog.a"), &lib.artifact).expect("write library");
    let driver = "#include <stdint.h>\n#include <stdio.h>\n\
        extern int64_t __mimoid_heap_in_use(void);\nextern void __mimoid_reset_heap(void);\n\
        extern void __mimoid_drop(int64_t);\nextern int64_t rethrow(int64_t);\n\
        int main(void) {\n\
        for (int n = 1; n <= 300; n += 299) {\n\
        int64_t r = rethrow(((int64_t)n << 1) | 1);\n\
        printf(\"%lld \", (long long)(r >> 1));\n__mimoid_drop(r);\n\
        printf(\"%lld\\n\", (long long)__mimoid_heap_in_use());\n}\n\
        __mimoid_reset_heap();\n\
        printf(\"%lld\\n\", (long long)__mimoid_heap_in_use());\nreturn 0;\n}\n";
    fs::write(dir.join("driver.c"), driver).expect("write driver");
    let cc = Command::new("cc")
        .current_dir(&dir)
        .args(["-pthread", "driver.c", "libprog.a", "-o", "driver"])
        .output()
        .expect("invoke cc");
    assert!(cc.status.success(), "{cc:?}");
    let out = Command::new(dir.join("driver")).output().expect("run");
    let _ = fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // The values that a program keeps, such as dictionaries, do not depend on the count.
    let words: Vec<&str> = text.split_whitespace().collect();
    assert!(
        matches!(words[..], ["1", one, "45150", many, "0"] if one == many),
        "{out:?}"
    );
}
