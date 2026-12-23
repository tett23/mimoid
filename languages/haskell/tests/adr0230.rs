//! Root ADR 0230: the order of type synonym declarations has no meaning, and a cycle of type
//! synonyms is an error. The outputs are GHC 9.10.3's.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, fnv1a64};

fn compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(path, src)| SourceText::utf8(*path, *src))
        .collect();
    compile_program(&sources)
}

fn compile_types(decls: &[&str]) -> Result<Vec<FrontendCoreModule>, String> {
    let src = format!(
        "module Main where\n\n{}\n\nmain :: IO ()\nmain = print (1 :: Int)\n",
        decls.join("\n")
    );
    compile(&[("Main.hs", &src)])
}

fn assert_error(decls: &[&str], expected: &str) {
    let err = compile_types(decls).expect_err("the synonyms are rejected");
    assert!(err.contains(expected), "expected {expected:?}, got {err:?}");
}

/// The functions of `Main`, as one fingerprint.
fn main_fingerprint(mods: &[FrontendCoreModule]) -> u64 {
    let funcs: Vec<String> = mods
        .iter()
        .flat_map(|m| &m.funcs)
        .filter(|f| f.name.starts_with("Main__"))
        .map(|f| format!("{f:?}"))
        .collect();
    assert!(!funcs.is_empty(), "no function of Main");
    fnv1a64(&funcs.join("\n"))
}

const CHAIN: [&str; 5] = [
    "type A = Maybe B",
    "type B = [C]",
    "type C = (D, Int)",
    "type D = Either E Bool",
    "type E = Char",
];

#[test]
fn adr0230_i1_order_of_synonyms_has_no_meaning() {
    let three = ["type A = Maybe B", "type B = [C]", "type C = Int"];
    let program = |decls: &[&str], value: &str| {
        format!(
            "module Main where\n\n{}\n\nvalue :: A\nvalue = {value}\n\nmain :: IO ()\nmain = print value\n",
            decls.join("\n")
        )
    };
    let fingerprints = |orders: &[Vec<&str>], value: &str| -> Vec<u64> {
        orders
            .iter()
            .map(|o| {
                let src = program(o, value);
                main_fingerprint(&compile(&[("Main.hs", &src)]).expect(&src))
            })
            .collect()
    };
    let orders: Vec<Vec<&str>> = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ]
    .iter()
    .map(|o| o.iter().map(|&i| three[i]).collect())
    .collect();
    let same = fingerprints(&orders, "Just [1, 2]");
    assert!(same.iter().all(|f| *f == same[0]), "{same:x?}");

    let orders: Vec<Vec<&str>> = [[0, 1, 2, 3, 4], [4, 3, 2, 1, 0], [2, 0, 4, 1, 3]]
        .iter()
        .map(|o| o.iter().map(|&i| CHAIN[i]).collect())
        .collect();
    let value = "Just [(Left 'x', 1), (Right True, 2)]";
    let same = fingerprints(&orders, value);
    assert!(same.iter().all(|f| *f == same[0]), "{same:x?}");
    let mods = compile(&[("Main.hs", &program(&orders[0], value))]).expect("the chain compiles");
    assert_e2e_wasm_and_native(&mods, "Just [(Left 'x',1),(Right True,2)]\n");
}

#[test]
fn adr0230_i1_later_synonyms_work_everywhere() {
    let m = r#"module M (Public, unwrap) where

type Public = Maybe Hidden
type Hidden = Int

unwrap :: Public -> Hidden
unwrap (Just n) = n
unwrap Nothing = 0
"#;
    let main = r#"{-# LANGUAGE PatternSynonyms #-}
module Main where

import M

type P a = Q a Int
type Q x y = Either y [x]

type F = G
type G = Maybe

type T = [U]
type U = (V, Bool)
type V = Int

class Measure a where
  measure :: a -> T -> V

instance Measure Bool where
  measure b us = length us + (if b then 1 else 0)

data Box = Box T

pattern Single :: U -> T
pattern Single u = [u]

p :: P Char
p = Right "ab"

f :: F Int
f = Just 3

total :: Box -> V
total (Box us) = go us
  where
    go :: T -> V
    go [] = 0
    go ((n, _) : rest) = n + go rest

first :: T -> V
first (Single (n, _)) = n
first _ = -1

public :: Public
public = Just 7

main :: IO ()
main = do
  print p
  print f
  print (measure True [(1, True)], total (Box [(1, True), (2, False)]))
  print (first [(5, True)], first [], unwrap public)
"#;
    let mods = compile(&[("Main.hs", main), ("M.hs", m)]).expect("later synonyms compile");
    assert_e2e_wasm_and_native(&mods, "Right \"ab\"\nJust 3\n(2,3)\n(5,-1,7)\n");
}

/// A synonym without all of its arguments is the same error in both orders.
#[test]
fn adr0230_i1_missing_arguments_are_the_same_error() {
    let uses = "type P = Q";
    let defines = "type Q x = [x]";
    assert_error(&[uses, defines], "type synonym 'Q' needs 1 arguments");
    assert_error(&[defines, uses], "type synonym 'Q' needs 1 arguments");
}

#[test]
fn adr0230_i2_cycles_are_errors() {
    for (decls, names) in [
        (&["type A = [A]"][..], "A"),
        (&["type A = [Main.A]"], "A"),
        (&["type A = Maybe B", "type B = [A]"], "A, B"),
        (
            &["type B = [A]", "type A = Maybe C", "type C = B"],
            "B, A, C",
        ),
        (
            &["type User = [A]", "type A = Maybe B", "type B = A"],
            "A, B",
        ),
        (&["type A = K Int A", "type K x y = x"], "A"),
    ] {
        let err = compile_types(decls).expect_err("a cycle is rejected");
        assert!(
            err.trim_end()
                .ends_with(&format!("cycle in type synonyms: {names}")),
            "{decls:?}: {err}"
        );
    }
}

#[test]
fn adr0230_i3_data_types_break_cycles() {
    let m = "module M (B) where\n\ntype B = Int\n";
    let main = r#"module Main where

import qualified M

type A = [T]
data T = T A | N

type L = [W]
newtype W = W L

type C = B
type B = Maybe M.B

depth :: A -> Int
depth [] = 0
depth (T a : ts) = max (1 + depth a) (depth ts)
depth (N : ts) = max 1 (depth ts)

width :: L -> Int
width ws = length ws + sum [width l | W l <- ws]

c :: C
c = Just 4

main :: IO ()
main = print (depth [N, T [T [N]]], width [W [], W [W []]], c)
"#;
    let mods = compile(&[("Main.hs", main), ("M.hs", m)]).expect("data types break cycles");
    assert_e2e_wasm_and_native(&mods, "(3,3,Just 4)\n");
}

/// The core of a program with synonyms is that of the program that writes out their types.
#[test]
fn adr0230_i4_output_is_unchanged() {
    for (decls, synonym, expanded, value) in [
        ("type N = Int", "N", "Int", "1"),
        (
            "type C = Char\ntype S = [C]\ntype P a = (a, S)",
            "P Int",
            "(Int, [Char])",
            "(1, \"a\")",
        ),
    ] {
        let fingerprint = |decls: &str, ty: &str| {
            let src = format!(
                "module Main where\n\n{decls}\n\nvalue :: {ty}\nvalue = {value}\n\nmain :: IO ()\nmain = print value\n"
            );
            main_fingerprint(&compile(&[("Main.hs", &src)]).expect("compile Haskell"))
        };
        assert_eq!(
            fingerprint(decls, synonym),
            fingerprint("", expanded),
            "{decls}"
        );
    }
}

#[test]
fn adr0230_i5_duplicate_synonyms_are_errors() {
    assert_error(
        &["type A = Int", "type A = Bool"],
        "type 'A' is defined twice",
    );
    assert_error(
        &["type A = Int", "type A = Int"],
        "type 'A' is defined twice",
    );
}
