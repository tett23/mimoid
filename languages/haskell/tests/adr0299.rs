//! ADR 0299: `BlockArguments`.
//!
//! The expected lines are the output of GHC 9.10.3.

use mimoid_hs::lower::parse_module;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::time::{Duration, Instant};

const HEAD: &str = r#"{-# LANGUAGE BlockArguments, LambdaCase, MultiWayIf #-}
module Main where

import Control.Monad (when)
import Data.Foldable (for_)

ap2 :: (a -> b) -> (c -> a) -> c -> b
ap2 f g x = f (g x)

g :: (a -> b) -> a -> b
g h x = h x

"#;

/// The body of `main` with blocks as arguments, with the same blocks in parentheses, and the
/// output of both.
const ARGUMENTS: (&str, &str, &str) = (
    r#"main :: IO ()
main = do
  when True do
    putStrLn "a"
  for_ [1 :: Int, 2] \i -> print i
  print (ap2 do (+ 1)
             do (* 2)
             (5 :: Int))
  print (fmap \case { 0 -> 1; n -> n } [0 :: Int, 2])
  print (id case Just 3 of { Just k | k > 2 -> k + 1; _ -> 0 :: Int })
  print (id let y = 4 in y + 1 :: Int)
  print (id if | even (3 :: Int) -> 1 | otherwise -> 7 :: Int)
  print (negate if True then 1 else 2 :: Int)
  print (1 + id do 2 * 3 :: Int)
  print (map (\f -> f 3) [\x -> x + 1 :: Int, id \y -> y * 2])
  print $ map do \x -> x + 1
           do [1, 2 :: Int]
  mapM_ print do
    [1 :: Int]
  print (g \case
    0 -> 'a'
    _ -> 'b'
    $ (0 :: Int))
  print (g (+ 1) 2 * id do 3 + 4 :: Int)
  print (g \cases { 1 -> 'p'; _ -> 'q' } (2 :: Int))
"#,
    r#"main :: IO ()
main = do
  when True (do
    putStrLn "a")
  for_ [1 :: Int, 2] (\i -> print i)
  print (ap2 (do (+ 1))
             (do (* 2))
             (5 :: Int))
  print (fmap (\case { 0 -> 1; n -> n }) [0 :: Int, 2])
  print (id (case Just 3 of { Just k | k > 2 -> k + 1; _ -> 0 :: Int }))
  print (id (let y = 4 in y + 1) :: Int)
  print (id (if | even (3 :: Int) -> 1 | otherwise -> 7) :: Int)
  print (negate (if True then 1 else 2) :: Int)
  print (1 + id (do 2 * 3) :: Int)
  print (map (\f -> f 3) [\x -> x + 1 :: Int, id (\y -> y * 2)])
  print $ map (do \x -> x + 1)
           (do [1, 2 :: Int])
  mapM_ print (do
    [1 :: Int])
  print (g (\case
    0 -> 'a'
    _ -> 'b')
    $ (0 :: Int))
  print (g (+ 1) 2 * id (do 3 + 4) :: Int)
  print (g (\cases { 1 -> 'p'; _ -> 'q' }) (2 :: Int))
"#,
    "a\n1\n2\n11\n[1,2]\n4\n5\n7\n-1\n7\n[4,6]\n[2,3]\n1\n'a'\n21\n'q'\n",
);

const APPLIED: (&str, &str, &str) = (
    r#"main :: IO ()
main = do
  print (do { (+ 1) } (3 :: Int))
  print (case True of { True -> (+); False -> (-) } 5 (2 :: Int))
  print (\case { 0 -> 'z'; _ -> 's' } (0 :: Int))
"#,
    r#"main :: IO ()
main = do
  print ((do { (+ 1) }) (3 :: Int))
  print ((case True of { True -> (+); False -> (-) }) 5 (2 :: Int))
  print ((\case { 0 -> 'z'; _ -> 's' }) (0 :: Int))
"#,
    "4\n7\n'z'\n",
);

/// The forms that toml-parser 2.0.2.0 uses.
const TOML_PARSER: &str = r#"newtype P a = P { getP :: [Int] -> String -> (Int -> a -> Either String a) -> Either String a }

run :: P a -> Either String a
run (P k) = k [] "s" \_ r -> Right r

bump :: P Int -> P Int
bump (P m) = P \ctx str k -> m ctx str \n x -> getP (P \_ _ k' -> k' n (x + 1)) ctx str k

twice :: [Maybe Int] -> [Maybe Char]
twice = fmap $ fmap \case
  0 -> 'z'
  _ -> 's'

column :: (Int -> String) -> String
column f = f 4

width :: (Maybe Int -> String) -> String
width f = f (Just 80)

smart :: Int -> String
smart len
  | len > 0 =
      column \i ->
      width \case
        Just n | len > n - i -> "long"
        _ -> "short"
  | otherwise = "none"

message :: Maybe Int -> String
message kind =
  showString "kind: "
  case kind of
    Nothing -> "none"
    Just n -> show n

main :: IO ()
main = do
  print (run (bump (bump (P \_ _ k -> k 0 1))))
  print (twice [Just 0, Nothing, Just 3])
  mapM_ putStrLn [smart 77, smart 7, smart 0]
  mapM_ (putStrLn . message) [Nothing, Just 2]
  for_ (zip [1 :: Int ..] [('a', True)]) \(k, (a, _)) ->
    print (k, a)
"#;

const TOML_PARSER_OUT: &str = "Right 3\n[Just 'z',Nothing,Just 's']\nlong\nshort\nnone\n\
                               kind: none\nkind: 2\n(1,'a')\n";

fn check(body: &str, expected: &str) {
    let src = format!("{HEAD}{body}");
    let mods = compile_program(&[SourceText::utf8("Main.hs", src.as_str())])
        .unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0299_i1_a1_block_arguments_match_parenthesized() {
    let (blocks, parenthesized, out) = ARGUMENTS;
    check(blocks, out);
    check(parenthesized, out);
}

#[test]
fn adr0299_i2_a1_applied_blocks_match_parenthesized() {
    let (blocks, parenthesized, out) = APPLIED;
    check(blocks, out);
    check(parenthesized, out);
}

#[test]
fn adr0299_i4_block_in_a_pattern_is_an_error() {
    for def in [
        "f (T do 1) = 2",
        "f (T \\x -> x) = 2",
        "f x = case x of T do 1 -> 2",
    ] {
        let src = format!("module Main where\ndata T = T Int\n{def}\nmain = print 1\n");
        assert!(parse_module(&src).is_err(), "{src}");
    }
}

#[test]
fn adr0299_a2_toml_parser_forms_parse() {
    check(TOML_PARSER, TOML_PARSER_OUT);
}

/// `when True` over 24 nested blocks.
fn nested(open: &str) -> String {
    let mut src = "import Control.Monad\nmain :: IO ()\nmain = do\n".to_owned();
    for i in 1..=24 {
        src += &format!("{}when True {open}\n", " ".repeat(i));
    }
    src + &" ".repeat(25) + "print 1\n"
}

fn fastest_parse(src: &str) -> Duration {
    (0..5)
        .map(|_| {
            let start = Instant::now();
            parse_module(src).expect("parse");
            start.elapsed()
        })
        .min()
        .expect("a run")
}

#[test]
fn adr0299_a3_nested_blocks_parse_in_linear_time() {
    let (blocks, dollars) = (fastest_parse(&nested("do")), fastest_parse(&nested("$ do")));
    assert!(blocks <= dollars * 2, "{blocks:?} against {dollars:?}");
}
