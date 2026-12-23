//! Root ADR 0262: `case` evaluates what it takes apart only when a pattern needs it.
//! The outputs are GHC 9.10.3's.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn assert_output(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .unwrap_or_else(|e| panic!("{e} for\n{source}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0262_i1_case_forces_only_when_needed() {
    assert_output(
        r#"
{-# LANGUAGE BangPatterns, ScopedTypeVariables, ViewPatterns, PatternSynonyms, EmptyCase, MagicHash, UnboxedTuples #-}
module Main where

import Control.Exception
import GHC.Exts (Int (I#), Int#, (+#))

data D = D Int
data T = T Int
instance Eq T where
  _ == _ = True
instance Num T where
  fromInteger _ = T 0
  (+) = const
  (-) = const
  (*) = const
  abs = id
  signum = id
data Void

pattern Any :: a
pattern Any <- _

u :: Int
u = undefined

f :: Int -> Int
f y = case u of { _ -> z } where z = y + 1

arg, letVar, whereVar, patVar :: Int -> Int
arg x = case x of { _ -> 1 }
letVar n = let x = undefined + n in case x of { _ -> 1 }
whereVar n = case x of { _ -> 1 } where x = undefined + n
patVar n = case (undefined + n, 2 :: Int) of { (x, _) -> case x of { _ -> 1 } }

raise :: Int -> Int#
raise n = if n > 0 then error "raise" else 1#
{-# NOINLINE raise #-}

fWild, fVar, fBang, fView, fSyn :: Int -> Int
fWild _ = 1
fVar x = 1
fBang !x = 1
fView (const 5 -> x) = x
fSyn Any = 1
fLit :: T -> Int
fLit 3 = 1
fLit _ = 2

whereWild, whereBang :: Int -> Int
whereWild n = 1 where _ = u
whereBang n = 1 where !x = u

row :: String -> Int -> IO ()
row name value = do
  r <- try (evaluate value)
  putStrLn (name ++ ": " ++ either (\(e :: SomeException) -> "exception") show r)

main :: IO ()
main = do
  putStrLn "lazy"
  row "wild" (case u of { _ -> 1 })
  row "undefined" (case undefined of { _ -> 1 })
  row "parens" (case u of { (_) -> 1 })
  row "var" (case u of { x -> 1 })
  row "as" (case u of { x@_ -> 1 })
  row "error" (case error "a" of { _ -> 1 })
  row "guard" (case u of { _ | True -> 1 })
  row "where" (case u of { x -> y where y = 1 })
  row "outer where" (f 3)
  row "let" (case (let q = u in q + 1) of { _ -> 1 })
  row "if" (case (if undefined then u else 1) of { _ -> 1 })
  row "case" (case (case u of { 0 -> 1; _ -> 2 }) of { _ -> 1 })
  row "seq" (case seq u 1 of { _ -> 1 })
  row "function" (case (undefined :: Int -> Int) of { g -> 1 })
  row "string" (case (undefined :: String) of { s -> 1 })
  row "annotated" (case u of { (x :: Int) -> 1 })
  row "view" (case u of { (const 5 -> x) -> x })
  row "synonym" (case u of { Any -> 1; _ -> 2 })
  row "own literal" (case (undefined :: T) of { 3 -> 1; _ -> 2 })
  row "lazy var" (case u of { ~x -> 1 })
  row "lazy pair" (case undefined of { ~(a, b) -> 1 })
  case (undefined :: Int) of { _ -> putStrLn "ok" }
  putStrLn "same"
  row "bang wild" (case u of { !_ -> 1 })
  row "bang var" (case u of { !x -> 1 })
  row "use" (case u of { x -> x })
  row "data" (case undefined of { D _ -> 1 })
  row "pair" (case undefined of { (_, _) -> 1 })
  row "literal" (case u of { 1 -> 1; _ -> 2 })
  row "in pair" (case (u, 2) of { (_, y) -> y })
  row "bang in pair" (case (u, 2) of { (!_, y) -> y })
  row "guard uses" (case u of { x | x > 0 -> 1; _ -> 2 })
  row "second" (case undefined of { m | False -> 1; Just _ -> 2; Nothing -> 3 })
  row "second unit" (case undefined of { m | False -> 1; () -> 2 })
  row "second I#" (case u of { m | False -> 1; I# _ -> 2 })
  row "empty" (case (error "forced" :: Void) of {})
  row "unlifted var" (case raise 1 of { x -> 1 })
  row "unlifted wild" (case raise 1 of { _ -> 1 })
  row "let wild" (let _ = u in 1)
  row "let var" (let x = u in 1)
  row "let pair" (let (p, q) = undefined in 1)
  row "where wild" (whereWild 1)
  row "let bang var" (let !x = u in 1)
  row "let bang wild" (let !_ = u in 1)
  row "where bang var" (whereBang 1)
  row "fun wild" (fWild u)
  row "fun var" (fVar u)
  row "lambda wild" ((\_ -> 1) u)
  row "lambda var" ((\x -> 1) u)
  row "fun bang" (fBang u)
  row "lambda bang" ((\ !x -> 1) u)
  row "fun view" (fView u)
  row "fun synonym" (fSyn u)
  row "fun own literal" (fLit undefined)
  row "of argument" (arg u)
  row "of let" (letVar 1)
  row "of where" (whereVar 1)
  row "of pattern" (patVar 1)
  row "lazy pair used" (case undefined of { ~(a, b) -> a })
"#,
        "lazy\n\
         wild: 1\n\
         undefined: 1\n\
         parens: 1\n\
         var: 1\n\
         as: 1\n\
         error: 1\n\
         guard: 1\n\
         where: 1\n\
         outer where: 4\n\
         let: 1\n\
         if: 1\n\
         case: 1\n\
         seq: 1\n\
         function: 1\n\
         string: 1\n\
         annotated: 1\n\
         view: 5\n\
         synonym: 1\n\
         own literal: 1\n\
         lazy var: 1\n\
         lazy pair: 1\n\
         ok\n\
         same\n\
         bang wild: exception\n\
         bang var: exception\n\
         use: exception\n\
         data: exception\n\
         pair: exception\n\
         literal: exception\n\
         in pair: 2\n\
         bang in pair: exception\n\
         guard uses: exception\n\
         second: exception\n\
         second unit: exception\n\
         second I#: exception\n\
         empty: exception\n\
         unlifted var: exception\n\
         unlifted wild: exception\n\
         let wild: 1\n\
         let var: 1\n\
         let pair: 1\n\
         where wild: 1\n\
         let bang var: exception\n\
         let bang wild: exception\n\
         where bang var: exception\n\
         fun wild: 1\n\
         fun var: 1\n\
         lambda wild: 1\n\
         lambda var: 1\n\
         fun bang: exception\n\
         lambda bang: exception\n\
         fun view: 5\n\
         fun synonym: 1\n\
         fun own literal: 1\n\
         of argument: 1\n\
         of let: 1\n\
         of where: 1\n\
         of pattern: 1\n\
         lazy pair used: exception\n",
    );
}

#[test]
fn adr0262_i2_scrutinee_runs_once() {
    assert_output(
        r#"
import Data.IORef
import System.IO.Unsafe (unsafePerformIO)

counter :: IORef Int
counter = unsafePerformIO (newIORef 0)
{-# NOINLINE counter #-}

three :: Int -> Int
three n = unsafePerformIO (modifyIORef counter (+ 1) >> return n)
{-# NOINLINE three #-}

report :: Int -> IO ()
report value = do
  writeIORef counter 0
  print value
  readIORef counter >>= print

main :: IO ()
main = do
  report (case three 3 of { x | x > 5 -> x; y -> y + 10 })
  report (case three 3 of { _ -> 1 })
"#,
        "13\n\
         1\n\
         1\n\
         0\n",
    );
}

#[test]
fn adr0262_i3_unlifted_scrutinees() {
    assert_output(
        r#"
{-# LANGUAGE MagicHash, UnboxedTuples #-}
import Control.Exception
import GHC.Exts
import GHC.IO (IO (IO))

writes :: IO Int
writes = IO (\s0 -> case newArray# 1# (0 :: Int) s0 of
  (# s1, m #) -> case writeArray# m 0# 7 s1 of
    s2 -> case writeArray# m 0# 9 s2 of
      s3 -> readArray# m 0# s3)

raise :: Int -> Int#
raise n = if n > 0 then throw (ErrorCall "raise") else 1#
{-# NOINLINE raise #-}

main :: IO ()
main = do
  writes >>= print
  r <- try (evaluate (case raise 1 of { _ -> 1 :: Int }))
  putStrLn (either (\(ErrorCall m) -> m) show r)
"#,
        "9\n\
         raise\n",
    );
}
