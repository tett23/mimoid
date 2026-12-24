//! ADR 0295: `&&` and `||` are lowered to branches.
//!
//! The expected lines are the output of GHC 9.10.3.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

/// Which operands are evaluated, by the exception that each expression throws.
const OPERANDS: &str = r#"module Main where

import Control.Exception

t :: String -> Bool -> IO ()
t s b = do
  r <- try (evaluate b)
  putStrLn (s ++ " " ++ either (\(ErrorCall m) -> m) show r)

main :: IO ()
main = do
  t "1" (False && error "b")
  t "2" (True && error "b")
  t "3" (error "a" && error "b")
  t "4" (error "a" && False)
  t "5" (True || error "b")
  t "6" (False || error "b")
  t "7" (error "a" || error "b")
  t "8" (error "a" || True)
  t "9" ((&&) False (error "b"))
  t "10" ((|| error "b") True)
  t "11" ((error "a" ||) True)
  t "12" (seq ((&&) (error "a")) True)
  t "13" (foldr (&&) True [False, error "b"])
  t "14" (let x = error "a" && True in True || x)
  t "15" (uncurry (||) (True, error "b"))
  t "16" (const True (error "a" && True))
"#;

const OPERANDS_OUT: &str = "1 False\n2 b\n3 a\n4 a\n5 True\n6 b\n7 a\n8 a\n9 False\n10 True\n\
                            11 a\n12 True\n13 False\n14 True\n15 True\n16 True\n";

/// The recursion in the right operand, over 100,000 elements. Node.js runs it on its default
/// stack.
const TAIL_CALLS: &str = r#"module Main where

import qualified Data.Text as T
import qualified Prelude as P
import Prelude

allPositive :: [Int] -> Bool
allPositive [] = True
allPositive (y : ys) = y > 0 && allPositive ys

anyZero :: [Int] -> Bool
anyZero [] = False
anyZero (y : ys) = y == 0 || anyZero ys

qualified', prefix :: [Int] -> Bool
qualified' [] = True
qualified' (y : ys) = y > 0 P.&& qualified' ys
prefix [] = False
prefix (y : ys) = (||) (y == 0) (prefix ys)

inGuard :: [Int] -> Bool
inGuard (y : ys) | y > 0 = null ys || inGuard ys
inGuard _ = False

nested :: [Int] -> Bool
nested [] = True
nested (y : ys) = not (y == 0) && (y > 0 && nested ys)

-- The derived `==` compares the last field in the right operand of `&&`.
data L = N | C Int L deriving Eq

build :: Int -> L
build 0 = N
build n = C n (build (n - 1))

-- An operator of the same name as the one of the Prelude keeps its own meaning.
own :: Bool
own = let a && b = P.not a P.|| b in False && False

main :: IO ()
main = do
  let xs = [1 .. 100000] :: [Int]
      s = T.replicate 100000 (T.pack "a")
  print [allPositive xs, anyZero xs, qualified' xs, prefix xs, inGuard xs, nested xs]
  print (T.any (> 'b') s, T.all (< 'b') s)
  print (build 100000 == build 100000)
  print (own, length (filter id [x > 5 && x < 9 || x == 1 | x <- [1 .. 20 :: Int]]))
"#;

const TAIL_CALLS_OUT: &str = "[True,False,True,False,True,True]\n(False,True)\nTrue\n(True,4)\n";

fn check(program: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn adr0295_i1_i3_operands_are_evaluated_like_ghc() {
    check(OPERANDS, OPERANDS_OUT);
}

#[test]
fn adr0295_i2_i3_right_operand_is_a_tail_call() {
    check(TAIL_CALLS, TAIL_CALLS_OUT);
}
