//! Root ADR 0283: only the bodies of the base library that a program uses are inferred and
//! lowered.

use mimoid::frontend_ir::{FrontendCoreModule, FrontendFunc};
use mimoid_hs::program::{
    BASE_LIBRARY, HaskellCompileOptions, analyze_program, compile_program,
    compile_program_to_output, compile_program_with_exports, compile_with_bodies,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::symbol_name;

const PUT_STR_LN: &str = "main :: IO ()\nmain = putStrLn \"a\"\n";

const EXP: &str = "main :: IO ()\nmain = print (exp 1.5 :: Double)\n";

const FFI: &str = r#"{-# LANGUAGE ForeignFunctionInterface #-}
module Main where

foreign import ccall "abs" c_abs :: Int -> IO Int

main :: IO ()
main = c_abs (-3) >>= print
"#;

const MAP: &str = r#"module Main (main) where

import Data.Char (toUpper)
import Data.List (sortBy)
import qualified Data.Map as M

main :: IO ()
main = do
  let m = M.fromListWith (+) [(w, 1 :: Int) | w <- words "a b a c b a"]
  mapM_ print (sortBy (\x y -> compare (snd y) (snd x)) (M.toList m))
  putStrLn (map toUpper "done")
"#;

const TEXT: &str = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.Text as T

main :: IO ()
main = putStrLn (T.unpack (T.toUpper (T.pack "abc")))
"#;

/// The methods of `T` are all defaults, and those of `U` too, but its class has a superclass.
const DEFAULTS: &str = r#"module Main where

data T = T

instance Eq T

data U = U Int

instance Eq U where
  U a == U b = a == b

instance Ord U where
  U a <= U b = a <= b

main :: IO ()
main = print (U 1 /= U 2, max (U 1) (U 2) == U 2, compare (U 1) (U 3))
"#;

/// The front end refers to the functions of the base library for literals, `do` and ranges.
const SYNTAX: &str = r#"module Main where

data Color = Red | Green | Blue deriving (Show, Eq, Ord, Enum, Bounded)

main :: IO ()
main = do
  let n = 2 ^ (70 :: Int) :: Integer
  print (n + 1, 1.5e3 :: Double, 3 :: Int)
  print (take 3 [n ..], [1, 3 .. 9 :: Int])
  print ([Red ..], ['a' .. 'e'])
  print [x * y | x <- [1 .. 3 :: Int], y <- [x .. 3], odd (x + y)]
  print (read "12" :: Int, [minBound .. maxBound :: Color])
  r <- return (case n of { 5 -> "five"; _ -> "other" })
  putStrLn r
"#;

/// Instances that are a better match than the ones that the base library uses for
/// `Show Text` and `Eq ByteString`.
const OVERLAPPING: &str = r#"{-# LANGUAGE FlexibleInstances #-}
module Main where

import qualified Data.ByteString as B
import qualified Data.Text as T
import Data.Word (Word8)

instance {-# OVERLAPPING #-} Show [Char] where
  show _ = "user"

instance {-# OVERLAPPING #-} Eq [Word8] where
  _ == _ = True

main :: IO ()
main = do
  print "a"
  print (T.pack "a")
  print (B.unpack (B.pack [1, 2]) == B.unpack (B.pack [3, 4]))
  print (B.pack [1, 2] == B.pack [3, 4])
"#;

/// Derived instances of the base library's classes for functors, `Debug.Trace` and `Strict`.
const DERIVED: &str = r#"{-# LANGUAGE DeriveTraversable, Strict #-}
module Main where

import Debug.Trace (trace)

data Tree a = Leaf | Node (Tree a) a (Tree a) deriving (Show, Functor, Foldable, Traversable)

main :: IO ()
main = do
  let t = Node Leaf 1 (Node Leaf 2 Leaf) :: Tree Int
  print (fmap (+ 1) t, sum t, elem 2 t)
  print (traverse (\x -> if x > 0 then Just (x * 2) else Nothing) t)
  trace "traced" (print (length t))
"#;

/// Type families, equalities, strings in types and type arguments, in the bodies of `Fam`.
fn families() -> [SourceText; 2] {
    [
        SourceText::utf8("Main.hs", include_str!("fixtures/adr0283/UsesFam.hs")),
        SourceText::utf8("Fam.hs", include_str!("fixtures/adr0283/Fam.hs")),
    ]
}

fn bodies(
    source: &str,
    options: &HaskellCompileOptions,
    all: bool,
) -> (FrontendCoreModule, Vec<String>) {
    bodies_of(&[SourceText::utf8("Main.hs", source)], options, all)
}

fn bodies_of(
    files: &[SourceText],
    options: &HaskellCompileOptions,
    all: bool,
) -> (FrontendCoreModule, Vec<String>) {
    let (output, bodies) = compile_with_bodies(files, options, all).expect("compile");
    (output.core, bodies)
}

/// The names of the functions that the lowering makes and numbers, without the first digit.
const NUMBERED: [&str; 5] = ["__lam", "__loc", "__text", "__addr", "__dict"];

/// The text of `items`, without their order and without the numbers in names.
fn shape<T: std::fmt::Debug>(items: &[T]) -> Vec<String> {
    let mut out: Vec<String> = items
        .iter()
        .map(|item| {
            let mut text = String::new();
            let mut skips = false;
            for c in format!("{item:?}").chars() {
                skips = c.is_ascii_digit()
                    && (skips || text.ends_with('_') || NUMBERED.iter().any(|n| text.ends_with(n)));
                if !skips {
                    text.push(c);
                }
            }
            text
        })
        .collect();
    out.sort();
    out
}

/// The functions without the helpers for host effects that no function uses. The front end makes
/// one when it lowers a function of the base library that needs it.
fn used_functions(core: &FrontendCoreModule) -> Vec<FrontendFunc> {
    let mut funcs = core.funcs.clone();
    loop {
        let texts: Vec<String> = funcs.iter().map(|f| format!("{:?}", f.body)).collect();
        let before = funcs.len();
        funcs.retain(|f| {
            let name = format!("\"{}\"", f.name);
            !f.name.starts_with("_hs_io_") || texts.iter().any(|t| t.contains(&name))
        });
        if funcs.len() == before {
            return funcs;
        }
    }
}

fn assert_same_core(name: &str, source: &str, options: &HaskellCompileOptions) {
    assert_same_core_of(name, &[SourceText::utf8("Main.hs", source)], options);
}

fn assert_same_core_of(name: &str, files: &[SourceText], options: &HaskellCompileOptions) {
    let (all, _) = bodies_of(files, options, true);
    let (used, _) = bodies_of(files, options, false);
    let (a, b) = (shape(&used_functions(&all)), shape(&used_functions(&used)));
    let only = |xs: &[String], ys: &[String]| -> Vec<String> {
        xs.iter()
            .filter(|x| ys.binary_search(x).is_err())
            .take(3)
            .cloned()
            .collect()
    };
    assert_eq!(
        (only(&a, &b), only(&b, &a)),
        (Vec::new(), Vec::new()),
        "{name}"
    );
    assert_eq!(a.len(), b.len(), "{name}");
    let funcs =
        |m: &FrontendCoreModule| -> Vec<String> { m.cafs.iter().map(|c| c.func.clone()).collect() };
    assert_eq!(shape(&funcs(&all)), shape(&funcs(&used)), "{name}");
    assert_eq!(
        shape(&all.host_effects),
        shape(&used.host_effects),
        "{name}"
    );
}

#[test]
fn adr0283_i1_used_bodies_give_the_same_core() {
    let options = HaskellCompileOptions::default();
    for (name, source) in [
        ("putStrLn", PUT_STR_LN),
        ("exp", EXP),
        ("ffi", FFI),
        ("map", MAP),
        ("text", TEXT),
        ("defaults", DEFAULTS),
        ("syntax", SYNTAX),
        ("overlapping", OVERLAPPING),
        ("derived", DERIVED),
        ("print", "main :: IO ()\nmain = print (1 :: Int)\n"),
    ] {
        assert_same_core(name, source, &options);
    }
}

/// `Fam` counts as a module of the base library, so each of its bodies is inferred on its own.
/// The expected output is that of GHC 9.14.1.
#[test]
fn adr0283_i1_bodies_with_type_families_are_the_same() {
    let options = HaskellCompileOptions::default();
    let files = families();
    assert_same_core_of("families", &files, &options);
    let (output, names) = compile_with_bodies(&files, &options, false).expect("compile");
    let (_, without) = bodies(PUT_STR_LN, &options, false);
    assert!(names.len() > without.len() + 20, "{}", names.len());
    assert_e2e_wasm_and_native(&[output.core], include_str!("fixtures/adr0283/UsesFam.out"));
}

#[test]
fn adr0283_i1_all_instances_are_kept_on_request() {
    let options = HaskellCompileOptions {
        keep_all_instances: true,
        ..HaskellCompileOptions::default()
    };
    assert_same_core("map", MAP, &options);
    let files = [SourceText::utf8("Main.hs", MAP)];
    let (output, _) = compile_with_bodies(&files, &options, false).expect("compile");
    let (prog, _) = analyze_program(&files).expect("analyze");
    assert_eq!(output.interface.instances.len(), prog.instances.len());
}

/// A caller can export a function of the base library, and its functions take dictionaries.
#[test]
fn adr0283_i1_exports_are_used() {
    let source = "module M where\nimport Data.List (sort)\ntwice :: Ord a => [a] -> [a]\ntwice = sort . sort\n";
    let files = [SourceText::utf8("M.hs", source)];
    for export in ["twice", "partition"] {
        let core = compile_program_with_exports(&files, &[export.to_owned()]).expect("compile");
        assert!(
            core[0].funcs.iter().any(|f| f.is_pub && f.name == export),
            "{export}"
        );
    }
}

#[test]
fn adr0283_i1_programs_run() {
    for (source, expected) in [
        (MAP, "(\"a\",3)\n(\"b\",2)\n(\"c\",1)\nDONE\n"),
        (DEFAULTS, "(True,True,LT)\n"),
        (
            DERIVED,
            "(Node Leaf 2 (Node Leaf 3 Leaf),3,True)\nJust (Node Leaf 2 (Node Leaf 4 Leaf))\n2\n",
        ),
        (
            SYNTAX,
            "(1180591620717411303425,1500.0,3)\n\
             ([1180591620717411303424,1180591620717411303425,1180591620717411303426],[1,3,5,7,9])\n\
             ([Red,Green,Blue],\"abcde\")\n\
             [2,6]\n(12,[Red,Green,Blue])\nother\n",
        ),
    ] {
        let mods = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
        assert_e2e_wasm_and_native(&mods, expected);
    }
}

#[test]
fn adr0318_i1_a1_unused_io_bodies_are_not_processed() {
    let options = HaskellCompileOptions::default();
    let read_file = "main :: IO ()\nmain = readFile \"a\" >>= putStr\n";
    // This one shows that the names below are those of the front end.
    let handles = "import System.IO\n\nmain :: IO ()\nmain = openFile \"a\" ReadMode >>= hGetContents' >>= putStr . filter (/= 'a')\n";
    for (source, used, unused) in [
        (
            PUT_STR_LN,
            &["putStrLn"][..],
            &["filter", "openFile", "readFile", "hGetContents'"][..],
        ),
        (read_file, &["readFile"], &["openFile"]),
        (
            handles,
            &["filter", "openFile", "hGetContents'"],
            &["readFile"],
        ),
    ] {
        let (_, names) = bodies(source, &options, false);
        let has = |function: &str| {
            let modules = ["Prelude", "GHC__Internal__IO"];
            let is_function = |n: &str| {
                let is_in = |m: &&str| n.starts_with(&format!("{m}__"));
                modules.iter().any(is_in) && symbol_name(n) == function
            };
            names.iter().any(|n| is_function(n))
        };
        for function in used {
            assert!(has(function), "{function} is not in {names:?}");
        }
        for function in unused {
            assert!(!has(function), "{function} is in {names:?}");
        }
        println!("{} functions of the base library", names.len());
    }
}

#[test]
fn adr0283_i3_output_is_deterministic() {
    let options = HaskellCompileOptions::default();
    let core = |_| format!("{:?}", bodies(MAP, &options, false).0);
    let [a, b] = [0, 1].map(core);
    assert!(a == b);
}

/// The bodies of the base library do not use the overlapping instances of `Main`.
#[test]
fn adr0283_i4_later_instances_do_not_change_library_bodies() {
    let mods = compile_program(&[SourceText::utf8("Main.hs", OVERLAPPING)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("fixtures/adr0283/Overlapping.out"));
}

#[test]
fn adr0283_i5_unused_user_bodies_are_checked() {
    let source = "main :: IO ()\nmain = putStrLn \"a\"\n\nunused :: Int\nunused = 'c'\n";
    let files = [SourceText::utf8("Main.hs", source)];
    let options = HaskellCompileOptions::default();
    let used = compile_with_bodies(&files, &options, false).map(|_| ());
    let all = compile_with_bodies(&files, &options, true).map(|_| ());
    assert!(
        used.as_ref().is_err_and(|e| e.contains("'unused'")),
        "{used:?}"
    );
    assert_eq!(used, all);
}

/// A program does not report the errors in the bodies that it does not use, so this infers and
/// lowers every body of every module.
#[test]
fn adr0283_i2_every_library_body_compiles() {
    let imports: String = BASE_LIBRARY
        .iter()
        .map(|(name, _)| format!("import qualified {name}\n"))
        .collect();
    // Without `main` and exports, a caller can use every function.
    let source = format!("module All where\n{imports}");
    let files = [SourceText::utf8("All.hs", &source)];
    let output =
        compile_program_to_output(&files, &[], &HaskellCompileOptions::default()).expect("compile");
    let (prog, _) = analyze_program(&files).expect("analyze");
    assert_eq!(output.interface.instances.len(), prog.instances.len());
    assert!(prog.instances.len() > 500);
}
