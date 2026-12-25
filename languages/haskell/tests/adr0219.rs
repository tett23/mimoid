//! ADR 0219: long string literals and long list expressions. The expected values are GHC
//! 9.10.3's.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1_start};
use std::fs;
use std::process::Command;

/// The longest string that is written as nested `Cons`.
const INLINE_STRING_CHARS: usize = 2048;
/// The elements of one chunk of a list.
const LIST_CHUNK: usize = 128;

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell")
}

fn assert_output(src: &str, expected: &str) {
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1_start(&mods, expected);
}

/// The first `n` characters of `abc…xyzabc…`.
fn letters(n: usize) -> String {
    ('a'..='z').cycle().take(n).collect()
}

/// The elements `f(0), …, f(n - 1)`.
fn list(n: usize, f: impl Fn(usize) -> String) -> String {
    let items: Vec<String> = (0..n).map(f).collect();
    format!("[{}]", items.join(", "))
}

#[test]
fn adr0219_i1_long_strings() {
    let lengths = [0, 1, 2048, 2049, 4093, 100_000];
    let lines: String = lengths
        .iter()
        .map(|&n| format!("  summary \"{}\"\n", letters(n)))
        .collect();
    // Each character has another number of bytes, and the letters in front move them over the
    // ends of the chunks.
    let wide: String = (0..700).map(|_| "é€😀b").collect();
    let shifted: String = (0..4)
        .map(|n| format!("  summary \"{}{wide}\"\n", letters(n)))
        .collect();
    let a = letters(2049);
    assert_output(
        &format!(
            r#"module Main where

import Data.List (foldl')

summary :: String -> IO ()
summary s = print (length s, foldl' (\h c -> (h * 31 + fromEnum c) `mod` 1000003) 7 s)

main :: IO ()
main = do
{lines}{shifted}  print (map fromEnum (drop 2047 "{a}\NUL\233\8364\x1F600\&1\
    \z"))
  summary "{a}\NUL\233\8364\x1F600"
"#
        ),
        r#"(0,7)
(1,314)
(2048,870638)
(2049,989817)
(4093,232755)
(100000,769948)
(2800,50402)
(2801,906656)
(2802,192651)
(2803,800767)
[116,117,0,233,8364,128512,49,122]
(2053,655024)
"#,
    );
}

#[test]
fn adr0219_i1_long_strings_with_surrogates() {
    let a = letters(2049);
    assert_output(
        &format!(
            r#"module Main where

f :: String -> Int
f "{a}\xD800" = 1
f _ = 0

main :: IO ()
main = do
  let s = "\NUL\x7F\x80\x3FFF\x4000\x10FFFF\&{a}\xD800\xDFFF\xE000z"
  print (length s, map fromEnum (take 7 s), map fromEnum (drop 2054 s))
  print (map f [take 2049 (drop 6 s) ++ "\xD800", take 2049 (drop 6 s) ++ "\xFFFD"])
"#
        ),
        "(2059,[0,127,128,16383,16384,1114111,97],[117,55296,57343,57344,122])
[1,0]
",
    );
}

/// The strings of `error` and of `fromString`, and a program without `import`. `string` does not
/// match here: `==` of lists recurses, and 5000 elements overflow the default stack of Node.js.
#[test]
fn adr0219_i1_long_strings_everywhere() {
    let a = letters(5000);
    assert_output(
        &format!(
            r#"{{-# LANGUAGE OverloadedStrings #-}}
module Main where

import Control.Exception (ErrorCall (..), evaluate, try)
import qualified Data.ByteString.Char8 as B
import qualified Data.Text as T

bytes :: B.ByteString
bytes = "{a}"

text :: T.Text
text = "{a}"

string :: String -> Bool
string "{a}" = True
string _ = False

isBytes :: B.ByteString -> Bool
isBytes "{a}" = True
isBytes _ = False

main :: IO ()
main = do
  r <- try (evaluate (error "{a}" :: Int))
  case r of
    Left (ErrorCall m) -> print (length m, take 3 (drop 2047 m))
    Right n -> print n
  print (B.length bytes, B.take 3 (B.drop 4997 bytes), T.length text)
  print (length ("{a}" :: String))
  print [string "a", string "abd", isBytes bytes, isBytes (B.take 4999 bytes)]
"#
        ),
        r#"(5000,"tuv")
(5000,"fgh",5000)
5000
[False,False,True,False]
"#,
    );
    // The names of the module that unpacks the string are not in scope.
    let own_name = format!(
        "main :: IO ()\nmain = print (length \"{}\", unpackLit)\n\nunpackLit :: Int\nunpackLit = 3\n",
        letters(2049)
    );
    assert_output(&own_name, "(2049,3)\n");
    let no_name = own_name.split("\n\n").next().expect("the first part");
    let err = compile_program(&[SourceText::utf8("Main.hs", no_name)]).expect_err("no such name");
    assert!(err.contains("unpackLit"), "{err}");
}

/// The heap that a program holds after it reads the start of a string does not depend on the
/// length of the string.
#[test]
fn adr0219_i2_unpacks_lazily() {
    assert_output(
        &format!(
            "main :: IO ()\nmain = putStrLn (take 3 \"{}\")\n",
            letters(100_000)
        ),
        "abc\n",
    );
    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        TargetTriple::X86_64UnknownLinuxGnu
    } else {
        return;
    };
    let src = format!(
        "module Main (short, long) where\n\n\
         shortText :: String\nshortText = \"{}\"\n\n\
         longText :: String\nlongText = \"{}\"\n\n\
         short :: Int -> Int\nshort n = fromEnum (shortText !! n)\n\n\
         long :: Int -> Int\nlong n = fromEnum (longText !! n)\n",
        letters(2049),
        letters(100_000)
    );
    let exports = ["short".to_owned(), "long".to_owned()];
    let mods = compile_program_with_exports(&[SourceText::utf8("Main.hs", &src)], &exports)
        .expect("compile Haskell");
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::for_embedding()
    };
    let lib = compile_frontend_core(&mods[0], &opts).expect("compile library");
    let dir = std::env::temp_dir().join(format!("mimoid_adr0219_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    fs::write(dir.join("libprog.a"), &lib.artifact).expect("write library");
    // Each text is kept in its cell after the first use, with the part that was read.
    let driver = "#include <stdint.h>\n#include <stdio.h>\n\
        extern int64_t __mimoid_heap_in_use(void);\n\
        extern int64_t short_(int64_t) __asm__(PREFIX \"short\");\n\
        extern int64_t long_(int64_t) __asm__(PREFIX \"long\");\n\
        static long long added(int64_t (*f)(int64_t), int64_t n) {\n\
        int64_t before = __mimoid_heap_in_use();\n\
        f((n << 1) | 1);\n\
        return __mimoid_heap_in_use() - before;\n\
        }\n\
        int main(void) {\n\
        printf(\"%lld \", added(short_, 2));\n\
        printf(\"%lld \", added(long_, 2));\n\
        printf(\"%lld\\n\", added(long_, 99999));\n\
        return 0;\n\
        }\n";
    fs::write(dir.join("driver.c"), driver).expect("write driver");
    let prefix = if cfg!(target_os = "macos") { "_" } else { "" };
    let cc = Command::new("cc")
        .current_dir(&dir)
        .arg(format!("-DPREFIX=\"{prefix}\""))
        .args(["-pthread", "driver.c", "libprog.a", "-o", "driver"])
        .output()
        .expect("invoke cc");
    let cc_errors = String::from_utf8_lossy(&cc.stderr);
    assert!(cc.status.success(), "{cc_errors}");
    let out = Command::new(dir.join("driver")).output().expect("run");
    let _ = fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let used: Vec<i64> = stdout
        .split_whitespace()
        .map(|n| n.parse().expect("a number"))
        .collect();
    let [short, start, all] = used[..] else {
        panic!("{:?}: {stdout}", out.status);
    };
    assert_eq!(short, start, "bytes after three characters");
    assert!(start > 0 && all > 100 * start, "{stdout}");
}

#[test]
fn adr0219_i3_long_string_patterns() {
    let (p2049, p5000) = (letters(2049), letters(5000));
    assert_output(
        &format!(
            r#"{{-# LANGUAGE PatternSynonyms #-}}
module Main where

pattern Long :: String
pattern Long = "{p2049}"

f :: String -> Int
f "{p5000}" = 1
f ('b' : _) = 2
f _ = 0

g :: Maybe String -> Int
g (Just s@"{p5000}") = length s
g _ = 0

isLong :: String -> Bool
isLong Long = True
isLong _ = False

text :: Int -> String
text n = take n (cycle ['a' .. 'z'])

main :: IO ()
main = do
  let t = text 5000
  print (map f [t, text 4999, text 5001, init t ++ "?", "", 'b' : undefined])
  print (f (take 3000 t ++ '?' : undefined))
  print (g (Just t), g (Just ""), g Nothing)
  print (length Long, map isLong [Long, text 2049, text 2048, text 2050])
"#
        ),
        "[1,0,0,0,0,2]
0
(5000,0,0)
(2049,[True,True,False,False])
",
    );
}

// The compiler needs a while for a long list, so these tests leave out `wasm32-wasip1`.

#[test]
fn adr0219_i4_long_lists() {
    let lines: String = [128, 129, 256, 257, 4096, 8000]
        .iter()
        .map(|n| format!("  check {n} {}\n", list(*n, |i| i.to_string())))
        .collect();
    let src = format!(
        r#"module Main where

check :: Int -> [Int] -> IO ()
check n xs = print (length xs, inOrder 0 xs, take 3 (drop (n - 2) xs))

inOrder :: Int -> [Int] -> Bool
inOrder _ [] = True
inOrder n (x : xs) = if n == x then inOrder (n + 1) xs else False

main :: IO ()
main = do
{lines}"#
    );
    assert_e2e_wasm_and_native(
        &compile_hs(&src),
        "(128,True,[126,127])
(129,True,[127,128])
(256,True,[254,255])
(257,True,[255,256])
(4096,True,[4094,4095])
(8000,True,[7998,7999])
",
    );
}

/// The argument of `fromListN` (ADR 0183) is a list expression like any other.
#[test]
fn adr0219_i4_overloaded_lists() {
    let src = format!(
        r#"{{-# LANGUAGE OverloadedLists #-}}
module Main where

import qualified Data.Set as S

longSet :: S.Set Int
longSet = {}

main :: IO ()
main = print (S.size longSet, S.toList longSet == enumFromTo 0 299)
"#,
        list(300, |i| (299 - i).to_string())
    );
    assert_e2e_wasm_and_native(&compile_hs(&src), "(300,True)\n");
}

#[test]
fn adr0219_i4_elements_are_delayed() {
    let src = format!(
        "main :: IO ()\nmain = print (length {})\n",
        list(8000, |_| "undefined".to_owned())
    );
    assert_e2e_wasm_and_native(&compile_hs(&src), "8000\n");
}

/// A3: CI has to compile this one within its time limit.
#[test]
fn adr0219_i4_long_list_of_calls() {
    let src = format!(
        r#"module Main where

f :: Int -> Int
f n = if even n then n else f (3 * n + 1) - n

ofArgument :: Int -> [Int]
ofArgument n = {}

main :: IO ()
main = do
  print (sum (ofArgument 3), sum (ofArgument 5))
  print (take 3 (drop 126 (ofArgument 0)))
"#,
        list(8000, |i| format!("f (n + {i})"))
    );
    assert_e2e_wasm_and_native(&compile_hs(&src), "(48032000,48056000)\n[126,255,128]\n");
}

/// The depth of the body of `value`, in brackets of its `Debug` form, and the number of string
/// constants in it.
fn shape(src: &str) -> (usize, usize) {
    let mods = compile_hs(src);
    let func = mods[0]
        .funcs
        .iter()
        .find(|f| f.name.ends_with("value"))
        .expect("the function");
    let body = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(scope, || format!("{:?}", func.body))
            .expect("spawn")
            .join()
            .expect("the Debug form")
    });
    let (_, depth) = body.chars().fold((0_usize, 0), |(now, most), c| match c {
        '(' | '{' | '[' => (now + 1, most.max(now + 1)),
        ')' | '}' | ']' => (now - 1, most),
        _ => (now, most),
    });
    (depth, body.matches("StrLit(").count())
}

#[test]
fn adr0219_i5_short_literals_unchanged() {
    let main = "main :: IO ()\nmain = print (length value)\n";
    let string = |n| {
        format!(
            "module Main where\n\nvalue :: String\nvalue = \"{}\"\n\n{main}",
            letters(n)
        )
    };
    let (depth, constants) = shape(&string(INLINE_STRING_CHARS));
    assert!(depth >= INLINE_STRING_CHARS && constants == 0, "{depth}");
    let (depth, constants) = shape(&string(INLINE_STRING_CHARS + 1));
    assert!(depth < 20 && constants == 1, "{depth} {constants}");

    let numbers = |n| {
        let elements = list(n, |i| i.to_string());
        format!("module Main where\n\nvalue :: [Int]\nvalue = {elements}\n\n{main}")
    };
    let (inline, _) = shape(&numbers(LIST_CHUNK));
    assert!(inline >= LIST_CHUNK, "{inline}");
    let (chunked, _) = shape(&numbers(LIST_CHUNK + 1));
    let (more, _) = shape(&numbers(8 * LIST_CHUNK));
    assert!(
        chunked <= inline + 10 && more <= inline + 50,
        "{chunked} {more}"
    );

    // A program without a long string does not have the module that unpacks one.
    let uses_module = |src: &str| {
        let mods = compile_hs(src);
        mods.iter()
            .flat_map(|m| &m.funcs)
            .any(|f| f.name.contains("unpackLit"))
    };
    assert!(!uses_module(&string(INLINE_STRING_CHARS)));
    assert!(uses_module(&string(INLINE_STRING_CHARS + 1)));
}
