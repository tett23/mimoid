use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile_hs(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

#[test]
fn adr0142_i1_i2_prelude_scanl_finite_and_lazy() {
    let src = r#"
module Main where

main :: IO ()
main = do
  print (scanl (+) (0 :: Int) [])
  print (scanl (+) (0 :: Int) [1, 2, 3])
  print (take 4 (scanl (+) (0 :: Int) [1..]))
  print (head (scanl (+) (42 :: Int) (error "should not force tail")))
"#;
    let mods = compile_hs(src).expect("compile_program");
    assert_e2e_wasm_and_native(&mods, "[0]\n[0,1,3,6]\n[0,1,3,6]\n42\n");
}

#[test]
fn adr0142_i3_prelude_scanl1_scanr_scanr1_bounds() {
    let src = r#"
module Main where

main :: IO ()
main = do
  print (scanl1 (+) ([] :: [Int]))
  print (scanl1 (+) [5 :: Int])
  print (scanl1 (+) [1 :: Int, 2, 3])
  print (scanr (+) (0 :: Int) [])
  print (scanr (+) (0 :: Int) [1, 2, 3])
  print (scanr1 (+) ([] :: [Int]))
  print (scanr1 (+) [5 :: Int])
  print (scanr1 (+) [1 :: Int, 2, 3])
"#;
    let mods = compile_hs(src).expect("compile_program");
    assert_e2e_wasm_and_native(
        &mods,
        "[]\n[5]\n[1,3,6]\n[0]\n[6,5,3,0]\n[]\n[5]\n[6,5,3]\n",
    );
}

#[test]
fn adr0142_i4_str_pat_disabled_requires_string() {
    let src = r#"
module Main where

import qualified Data.Text as T

f :: T.Text -> Int
f "a" = 1
f _ = 0

main :: IO ()
main = print (f (T.pack "a"))
"#;
    let err = compile_hs(src).expect_err("expected type error without OverloadedStrings");
    assert!(
        err.contains("Text") || err.contains("Char"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0142_i5_i7_overloaded_strings_patterns_all_positions() {
    let src = r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.Text as T
import qualified Data.ByteString as BS
import Data.String (IsString(..))

newtype Label = Label String
  deriving (Eq)

instance IsString Label where
  fromString = Label

-- Text: LHS, case, lambda, pattern guard, list comprehension
textLhs :: T.Text -> Int
textLhs "" = 1
textLhs "ab" = 2
textLhs _ = 0

textCase :: T.Text -> Int
textCase t = case t of
  "" -> 10
  "hi" -> 20
  _ -> 30

textLam :: T.Text -> Int
textLam = \ "x" -> 7

textGuard :: T.Text -> Int
textGuard t
  | "" <- t = 100
  | "k" <- t = 200
  | otherwise = 300

textComp :: [(T.Text, Int)] -> [Int]
textComp xs = [v | ("k", v) <- xs]

textCompEmpty :: [(T.Text, Int)] -> [Int]
textCompEmpty xs = [v | ("", v) <- xs]

-- ByteString: LHS, case, lambda, pattern guard, list comprehension
bsLhs :: BS.ByteString -> Int
bsLhs "" = 1
bsLhs "ab" = 2
bsLhs _ = 0

bsCase :: BS.ByteString -> Int
bsCase b = case b of
  "" -> 10
  "hi" -> 20
  _ -> 30

bsLam :: BS.ByteString -> Int
bsLam = \ "x" -> 8

bsGuard :: BS.ByteString -> Int
bsGuard b
  | "" <- b = 100
  | "k" <- b = 200
  | otherwise = 300

bsComp :: [(BS.ByteString, Int)] -> [Int]
bsComp xs = [v | ("k", v) <- xs]

-- String: LHS, case, lambda, pattern guard, list comprehension
strLhs :: String -> Int
strLhs "" = 1
strLhs "ab" = 2
strLhs _ = 0

strCase :: String -> Int
strCase s = case s of
  "" -> 10
  "hi" -> 20
  _ -> 30

strLam :: String -> Int
strLam = \ "x" -> 9

strGuard :: String -> Int
strGuard s
  | "" <- s = 100
  | "k" <- s = 200
  | otherwise = 300

strComp :: [(String, Int)] -> [Int]
strComp xs = [v | ("k", v) <- xs]

-- User-defined IsString + Eq newtype: LHS, case, lambda, pattern guard, list comprehension
lblLhs :: Label -> Int
lblLhs "" = 1
lblLhs "ab" = 2
lblLhs _ = 0

lblCase :: Label -> Int
lblCase l = case l of
  "" -> 10
  "hi" -> 20
  _ -> 30

lblLam :: Label -> Int
lblLam = \ "x" -> 11

lblGuard :: Label -> Int
lblGuard l
  | "" <- l = 100
  | "k" <- l = 200
  | otherwise = 300

lblComp :: [(Label, Int)] -> [Int]
lblComp xs = [v | ("k", v) <- xs]

main :: IO ()
main = do
  print [textLhs "", textLhs "a", textLhs "ab", textLhs "c"]
  print [textCase "", textCase "a", textCase "hi", textCase "zz"]
  print (textLam "x")
  print [textGuard "", textGuard "k", textGuard "z"]
  print (textComp [("a", 1), ("k", 2), ("", 3), ("k", 4)])
  print (textCompEmpty [("a", 1), ("", 3), ("k", 4)])

  print [bsLhs "", bsLhs "a", bsLhs "ab", bsLhs "c"]
  print [bsCase "", bsCase "a", bsCase "hi", bsCase "zz"]
  print (bsLam "x")
  print [bsGuard "", bsGuard "k", bsGuard "z"]
  print (bsComp [("a", 1), ("k", 2), ("", 3), ("k", 4)])

  print [strLhs "", strLhs "a", strLhs "ab", strLhs "c"]
  print [strCase "", strCase "a", strCase "hi", strCase "zz"]
  print (strLam "x")
  print [strGuard "", strGuard "k", strGuard "z"]
  print (strComp [("a", 1), ("k", 2), ("", 3), ("k", 4)])

  print [lblLhs "", lblLhs "a", lblLhs "ab", lblLhs "c"]
  print [lblCase "", lblCase "a", lblCase "hi", lblCase "zz"]
  print (lblLam "x")
  print [lblGuard "", lblGuard "k", lblGuard "z"]
  print (lblComp [("a", 1), ("k", 2), ("", 3), ("k", 4)])
"#;
    let mods = compile_hs(src).expect("compile_program");
    let expected = concat!(
        "[1,0,2,0]\n[10,30,20,30]\n7\n[100,200,300]\n[2,4]\n[3]\n",
        "[1,0,2,0]\n[10,30,20,30]\n8\n[100,200,300]\n[2,4]\n",
        "[1,0,2,0]\n[10,30,20,30]\n9\n[100,200,300]\n[2,4]\n",
        "[1,0,2,0]\n[10,30,20,30]\n11\n[100,200,300]\n[2,4]\n",
    );
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0142_i6_overloaded_strings_pat_missing_instances() {
    let neither = r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

data Tag = Tag

f :: Tag -> Bool
f "a" = True
f _ = False

main :: IO ()
main = print (f Tag)
"#;
    let err_neither = compile_hs(neither).expect_err("expected missing IsString/Eq error");
    assert!(
        err_neither.contains("IsString") || err_neither.contains("Eq"),
        "unexpected error for neither: {err_neither}"
    );

    let no_eq = r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

import Data.String (IsString(..))

newtype OnlyIsString = OnlyIsString String

instance IsString OnlyIsString where
  fromString = OnlyIsString

f :: OnlyIsString -> Bool
f "a" = True
f _ = False

main :: IO ()
main = print (f (OnlyIsString "a"))
"#;
    let err_no_eq = compile_hs(no_eq).expect_err("expected missing Eq error");
    assert!(
        err_no_eq.contains("Eq"),
        "unexpected error for no Eq: {err_no_eq}"
    );

    let no_isstring = r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

newtype OnlyEq = OnlyEq String
  deriving (Eq)

f :: OnlyEq -> Bool
f "a" = True
f _ = False

main :: IO ()
main = print (f (OnlyEq "a"))
"#;
    let err_no_isstring = compile_hs(no_isstring).expect_err("expected missing IsString error");
    assert!(
        err_no_isstring.contains("IsString"),
        "unexpected error for no IsString: {err_no_isstring}"
    );
}

#[test]
fn adr0142_a2_assemble_like_text_list_comp_patterns() {
    let src = r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.Text as T
import Data.Char (isAlphaNum)

data Item
  = TDirective Int T.Text Int T.Text
  | TVerbatim Int T.Text

splitDirectiveName :: T.Text -> (T.Text, T.Text)
splitDirectiveName t =
  case T.span isAlphaNum (T.drop 1 t) of
    ("nomemo", rest)
      | Just suffix <- T.stripPrefix "-repeat" rest
      , maybe True (not . isAlphaNum . fst) (T.uncons suffix) -> ("nomemo-repeat", suffix)
    parts -> parts

highlightArg :: T.Text -> T.Text
highlightArg args = case T.words args of
  [name, "embed", language] -> name <> ":" <> language
  [name, kind] -> name <> "=" <> kind
  _ -> "bad"

main :: IO ()
main = do
  let items =
        [ TDirective 1 "start" 1 "root"
        , TDirective 2 "entry" 2 "expr"
        , TDirective 3 "nomemo" 3 "ws"
        , TDirective 4 "entry" 4 "stmt"
        , TDirective 5 "recover" 5 "lbl rule"
        , TVerbatim 6 "raw"
        ]
  let dirs = [(l, n, a) | TDirective l n _ a <- items]
  let entries = [T.unpack a | TDirective _ "entry" _ a <- items]
  let nomemos = [T.unpack a | TDirective _ "nomemo" _ a <- items]
  let recovers = [(T.unpack lab, T.unpack rule) | TDirective _ "recover" _ a <- items, [lab, rule] <- [T.words a]]
  let libConflicts = [l | (l, "module", _) <- take 1 dirs]
  print (splitDirectiveName "%nomemo-repeat 3")
  print (splitDirectiveName "%nomemo foo")
  print (highlightArg "code embed rust")
  print (highlightArg "str string")
  print entries
  print nomemos
  print recovers
  print libConflicts
"#;
    let mods = compile_hs(src).expect("compile_program");
    let expected = concat!(
        "(\"nomemo-repeat\",\" 3\")\n",
        "(\"nomemo\",\" foo\")\n",
        "\"code:rust\"\n",
        "\"str=string\"\n",
        "[\"expr\",\"stmt\"]\n",
        "[\"ws\"]\n",
        "[(\"lbl\",\"rule\")]\n",
        "[]\n",
    );
    assert_e2e_wasm_and_native(&mods, expected);
}
