use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

fn compile_hs_multi(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(name, src)| SourceText::utf8(*name, *src))
        .collect();
    compile_program(&sources).expect("compile_program")
}

#[test]
fn adr0136_i1_pattern_guards_fallback() {
    let src = r#"
module Main where

classify :: Maybe Int -> Int
classify m
  | Just x <- m, x > 10 = x * 2
  | Just x <- m, x > 0  = x + 1
  | Just _ <- m         = -1
  | otherwise           = 0

caseGuard :: Either String Int -> String
caseGuard e = case e of
  Right n
    | n > 0, mod n 2 == 0 -> "pos-even"
    | n > 0               -> "pos-odd"
  Left s
    | (c : _) <- s, c == '!' -> "bang"
  _ -> "other"

multiIfGuard :: Maybe Int -> Maybe Int -> Int
multiIfGuard a b = if
  | Just x <- a, Just y <- b, x + y > 10 -> x + y
  | Just x <- a -> x
  | Just y <- b -> y
  | otherwise -> 0

main :: IO ()
main = do
  print (classify (Just 12))
  print (classify (Just 5))
  print (classify (Just 0))
  print (classify Nothing)
  putStrLn (caseGuard (Right 4))
  putStrLn (caseGuard (Right 3))
  putStrLn (caseGuard (Left "!hi"))
  putStrLn (caseGuard (Left "ok"))
  print (multiIfGuard (Just 7) (Just 6))
  print (multiIfGuard (Just 3) (Just 4))
  print (multiIfGuard Nothing (Just 9))
  print (multiIfGuard Nothing Nothing)
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(
        &mods,
        "24\n6\n-1\n0\npos-even\npos-odd\nbang\nother\n13\n3\n9\n0\n",
    );
}

#[test]
fn adr0136_i2_let_guard_scoping() {
    let src = r#"
module Main where

import Data.Char (digitToInt, isDigit)

parsePair :: String -> Maybe Int
parsePair s
  | (a : b : _) <- s
  , isDigit a
  , isDigit b
  , let da = digitToInt a
  , let db = digitToInt b
  , let total = da * 10 + db
  , total > 20 = Just total
  | (a : _) <- s
  , let d = if isDigit a then digitToInt a else 0
  , d > 0 = Just d
  | otherwise = Nothing

main :: IO ()
main = do
  print (parsePair "42")
  print (parsePair "15")
  print (parsePair "7z")
  print (parsePair "xx")
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(&mods, "Just 42\nJust 1\nJust 7\nNothing\n");
}

#[test]
fn adr0136_i3_pattern_synonyms_forms() {
    let src = r#"
{-# LANGUAGE PatternSynonyms #-}
module Main where

data Box = Box Int String
  deriving (Eq, Show)

pattern Pair :: a -> b -> (a, b)
pattern Pair x y = (x, y)

pattern Zero :: Int
pattern Zero = 0

pattern Even :: Int
pattern Even <- ((\n -> mod n 2 == 0) -> True)

pattern BoxRec :: Int -> String -> Box
pattern BoxRec {boxNum, boxLabel} = Box boxNum boxLabel

describeNum :: Int -> String
describeNum Zero = "zero"
describeNum Even = "even"
describeNum _    = "odd"

swapPair :: (Int, String) -> (String, Int)
swapPair (Pair a b) = Pair b a

showBox :: Box -> String
showBox (BoxRec {boxNum = n, boxLabel = s}) = show n ++ ":" ++ s

showBoxPun :: Box -> String
showBoxPun (BoxRec {boxNum, boxLabel}) = show boxNum ++ "=" ++ boxLabel

showBoxWild :: Box -> String
showBoxWild (BoxRec {..}) = show boxNum ++ "/" ++ boxLabel

main :: IO ()
main = do
  putStrLn (describeNum 0)
  putStrLn (describeNum 4)
  putStrLn (describeNum 3)
  print (swapPair (Pair 1 "a"))
  let b = BoxRec {boxNum = 7, boxLabel = "ok"}
  putStrLn (showBox b)
  putStrLn (showBoxPun b)
  putStrLn (showBoxWild b)
  print (boxNum b)
  putStrLn (boxLabel b)
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(
        &mods,
        "zero\neven\nodd\n(\"a\",1)\n7:ok\n7=ok\n7/ok\n7\nok\n",
    );

    // Unidirectional pattern synonym must be rejected in expression position.
    let bad_src = r#"
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE ViewPatterns #-}
module Main where

pattern Pos <- ((\n -> n > 0) -> True)

main :: IO ()
main = print Pos
"#;
    let err = compile_program(&[SourceText::utf8("Main.hs", bad_src)])
        .expect_err("unidirectional pattern synonym in expression position must fail");
    assert!(
        err.contains("unidirectional") || err.contains("unknown") || err.contains("Pos"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0136_i4_view_patterns_evaluation() {
    let src = r#"
{-# LANGUAGE ViewPatterns #-}
module Main where

addOne :: Int -> Int
addOne x = x + 1

double :: Int -> Int
double x = x * 2

f :: Int -> Bool
f (addOne -> 10) = True
f _ = False

g :: (Int, Int) -> Int
g (addOne -> x, double -> y) = x + y

h :: Int -> Int
h (addOne -> (double -> z)) = z

inGuard :: Maybe Int -> Int
inGuard m
  | (fmap addOne -> Just n) <- m, n > 5 = n
  | otherwise = 0

main :: IO ()
main = do
  print (f 9)
  print (f 8)
  print (g (3, 4))
  print (h 5)
  print (inGuard (Just 5))
  print (inGuard (Just 2))
  print (inGuard Nothing)
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(&mods, "True\nFalse\n12\n12\n6\n0\n0\n");
}

#[test]
fn adr0136_i3_i4_record_pattern_synonym_with_view() {
    let diag_mod = r#"
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE ViewPatterns #-}
module Diag
  ( Diagnostic (DiagnosticWith, Diagnostic, diagLoc, diagMessage)
  , Part (..)
  ) where

data Part = Words String | LineCol Int Int
  deriving (Eq, Show)

data Diagnostic = DiagnosticWith Int [Part]
  deriving (Eq, Show)

renderParts :: [Part] -> String
renderParts [] = ""
renderParts (Words s : rest) = s ++ renderParts rest
renderParts (LineCol l c : rest) = show l ++ ":" ++ show c ++ renderParts rest

pattern Diagnostic :: Int -> String -> Diagnostic
pattern Diagnostic {diagLoc, diagMessage} <- DiagnosticWith diagLoc (renderParts -> diagMessage)
  where Diagnostic loc message = DiagnosticWith loc [Words message]
"#;
    let main_mod = r#"
module Main where

import Diag

describe :: Diagnostic -> String
describe (Diagnostic loc msg) = show loc ++ "|" ++ msg

describeRec :: Diagnostic -> String
describeRec (Diagnostic {diagLoc = l, diagMessage = m}) = show l ++ "@" ++ m

main :: IO ()
main = do
  let d1 = DiagnosticWith 3 [Words "err at ", LineCol 12 4]
  let d2 = Diagnostic 9 "plain"
  putStrLn (describe d1)
  putStrLn (describeRec d1)
  print (diagLoc d1)
  putStrLn (diagMessage d1)
  putStrLn (describe d2)
  putStrLn (diagMessage d2)
"#;
    let mods = compile_hs_multi(&[("Main.hs", main_mod), ("Diag.hs", diag_mod)]);
    assert_e2e_wasm_and_native(
        &mods,
        "3|err at 12:4\n3@err at 12:4\n3\nerr at 12:4\n9|plain\nplain\n",
    );
}

#[test]
fn adr0136_i5_pattern_as_identifier() {
    let src = r#"
module Main where

pattern :: Int -> Int
pattern x = x + 1

usePattern :: Int -> Int
usePattern p = let pattern = p * 2 in pattern + 1

main :: IO ()
main = do
  print (pattern 41)
  print (usePattern 5)
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(&mods, "42\n11\n");
}
