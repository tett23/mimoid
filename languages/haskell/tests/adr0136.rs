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

const VIEW_HEADER: &str = r#"{-# LANGUAGE LambdaCase, NamedFieldPuns, PatternSynonyms, RecordWildCards #-}
{-# LANGUAGE ScopedTypeVariables, UnboxedTuples, ViewPatterns #-}
module Main where

at :: Int -> [a] -> a
at i xs = xs !! i

data P = P { idx :: Int, items :: [Int] }

"#;

/// Checks a program after [`VIEW_HEADER`]. The expected outputs are those of GHC 9.10.3.
fn assert_views(program: &str, expected: &str) {
    let mods = compile_hs(&format!("{VIEW_HEADER}{program}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0136_i4_views_use_the_arguments_on_the_left() {
    let program = r#"
plain n (at n -> r) = r

signed :: Int -> [Int] -> Int
signed n (at n -> r) = r

chain n (at n -> m) (at m -> r) = r

n <+> (at n -> r) = r

as x@(subtract 1 -> y) (subtract x -> z) = (x, y, z)

lazy ~(n, _) (at n -> r) = r

unused n ~(at n -> r) = n

bang !n (at n -> !r) = r

typed (n :: Int) (at n -> (r :: Char)) = r

operator (+++) ((1 +++) -> r) = r

function k (k -> r) = r

equal :: (Eq a, Show a) => a -> a -> String
equal x ((== x) -> True) = show x
equal _ (show -> s) = s

anyIndex :: Integral a => a -> [b] -> b
anyIndex n (at (fromIntegral n) -> r) = r

next n (at n -> 'b') = 1
next m (at 0 -> 'a') = m + 10
next _ _ = 99

inside n ((\x -> x + n) -> r) ((\n -> n + 1) -> s) (subtract n -> t) = (r, s, t)

twice n (subtract n -> r) = r + r

class C a where
  m :: Int -> a -> Int
  m n (const n -> r) = r + 1

instance C Int where
  m n (subtract n -> r) = r

instance C Bool

main :: IO ()
main = do
  print ((plain 1 "ab", signed 1 [5, 6]), (chain 1 [0, 2] "abc", 1 <+> "ab"))
  print (as 3 (10 :: Int), lazy (1, ()) "ab", (unused 1 (undefined :: String), bang 1 "ab"))
  print (typed 1 "ab", operator (+) (2 :: Int), operator (-) 5)
  print (function length "abc", function not True, (equal 1 (1 :: Int), equal True False))
  print (anyIndex (1 :: Integer) "ab", anyIndex (0 :: Int) [True])
  print ((next 1 "ab", next 1 "ac", next 1 "cc"), inside 1 (2 :: Int) (10 :: Int) (20 :: Int))
  print (twice 1 (2 :: Int), m 3 (10 :: Int), m 3 True)
"#;
    assert_views(
        program,
        "(('b',6),('c','b'))\n((3,2,7),'b',(1,'b'))\n('b',3,-4)\n(3,False,(\"1\",\"False\"))\n('b',True)\n((1,11,99),(3,11,19))\n(2,7,4)\n",
    );
}

#[test]
fn adr0136_i4_views_use_the_patterns_on_the_left_in_a_group() {
    let program = r#"
data Q = Q Int [Int]

pattern Pick n r <- (n, at n -> r)

pattern One x <- [x]

pair (n, at n -> r) = r

triple (n, at n -> m, at m -> r) = r

maybes (Just n) (at n -> Just r) = r
maybes _ _ = 'z'

con (Q n (at n -> r)) = r

list [x, (subtract x -> d)] = d
list _ = 0

cons (n : (subtract n -> r) : _) = r
cons _ = 0

asInside x@(const x -> y) = (x, y :: Int)

nested n (subtract n -> m@(subtract n -> k)) = (m, k)

lazy ~(n, at n -> r) = r

unboxed :: (# Int, String #) -> Char
unboxed (# n, (at n -> r) #) = r

record P { idx = n, items = (at n -> r) } = r

reversed P { items = xs, idx = ((\k -> at k xs) -> r) } = r

pun P { idx, items = (at idx -> r) } = r

dots P { idx = n, .. } (at (n + length items) -> r) = r

synonym (One n) (at n -> r) = r

next (n, at n -> 'x') = n
next (m, at 0 -> 'a') = m + 10
next (n, s) = n + length s

main :: IO ()
main = do
  print (pair (1, "ab"), triple (1, [0, 2], "abc"))
  print (maybes (Just 1) [Nothing, Just 'b'], maybes (Just 0) [Nothing], maybes Nothing [])
  print (con (Q 1 [5, 6]), list [3, 10 :: Int], (cons [1 :: Int, 5], asInside 3))
  print (nested 1 (5 :: Int), lazy (1, "ab"), unboxed (# 1, "ab" #))
  print (record (P 1 [5, 6]), reversed (P 1 [5, 6]), (pun (P 1 [5, 6]), dots (P 1 [5]) "abc"))
  print (case (1, "ab") of Pick n r -> (n, r), synonym [1] "ab")
  print (map next [(1, "ax"), (1, "ab"), (1, "bb")])
"#;
    assert_views(
        program,
        "('b','c')\n('b','z','z')\n(6,7,(4,(3,3)))\n((4,3),'b','b')\n(6,6,(6,'c'))\n((1,'b'),'b')\n[1,11,3]\n",
    );
}

#[test]
fn adr0136_i4_views_use_the_left_in_every_binding_form() {
    let program = r#"
guarded p q
  | Just n <- p, (at n -> r, m) <- q, (at m -> 'q') <- "pq" = r
  | otherwise = 'z'

withWhere (n, at n -> r) = g r
  where g c = (c, n)

main :: IO ()
main = do
  print (case (1, "ab") of (n, at n -> r) -> r)
  print (let (n, at n -> r) = (1, "ab") in r)
  print r
  print ((\n (at n -> r) -> r) 1 "ab", (\(n, at n -> r) -> r) (1, "ab"))
  print ((\case (n, at n -> r) -> r) (1, "ab"))
  print ((\cases { 0 _ -> 'z'; n (at n -> r) -> r }) 1 "ab")
  (n, at n -> s) <- return (1, "cd")
  print (n, s)
  print [t | (k, at k -> t) <- [(1, "ab"), (0, "cd")]]
  print (guarded (Just 1) ("ab", 1), guarded (Just 1) ("ab", 0), guarded Nothing ("ab", 1))
  print (withWhere (1, "ab"))
  where (n, at n -> r) = (1, "ef")
"#;
    assert_views(
        program,
        "'b'\n'b'\n'f'\n('b','b')\n'b'\n'b'\n(1,'d')\n\"bc\"\n('b','z','z')\n('b',1)\n",
    );
}

/// The name of the pattern on the left hides the same name outside.
#[test]
fn adr0136_i4_views_prefer_the_left_to_outer_names() {
    let program = r#"
n :: Int
n = 0

top n (at n -> r) = r

outer (at n -> r) n = (r, n)

inLet n = let g n (at n -> r) = r in g (n + 1) "abc"

inLambda n = (\n (at n -> r) -> r) (n + 1) "abc"

inGuard n p | (n, at n -> r) <- p = r

main :: IO ()
main = do
  print ((top 1 "ab", outer "ab" 1), inLet 1, (inLambda 1, inGuard 0 (1, "ab")))
  print (case (1, "ab") of (n, at n -> r) -> r)
  (n, at n -> r) <- return (1, "ab")
  print (r, [q | (n, at n -> q) <- [(0, "cd")]])
"#;
    assert_views(program, "(('b',('a',1)),'c',('c','b'))\n'b'\n('b',\"c\")\n");
}

#[test]
fn adr0136_i4_views_do_not_use_the_right() {
    for definition in [
        "f (at n -> r) n = r",
        "f (at n -> r, n) = r",
        "f P { items = (at n -> r), idx = n } = r",
        "f = \\(at n -> r) n -> r",
    ] {
        let src = format!("{VIEW_HEADER}{definition}\n\nmain :: IO ()\nmain = print 1\n");
        let e = compile_program(&[SourceText::utf8("Main.hs", src)]).expect_err(definition);
        assert!(e.contains("unknown function 'n'"), "{definition}: {e}");
    }
}

#[test]
fn adr0136_i4_views_use_the_dictionaries_on_the_left() {
    let program = r#"{-# LANGUAGE ViewPatterns, ExistentialQuantification #-}
data Shown = forall a. Show a => Shown a

both (Shown x) (const (show x) -> s) = s

pair (Shown x, (++ show x) -> s) = s

main = do
  putStrLn (both (Shown (12 :: Int)) ())
  putStrLn (both (Shown True) 'c')
  putStrLn (pair (Shown 'c', "is "))
"#;
    assert_e2e_wasm_and_native(&compile_hs(program), "12\nTrue\nis 'c'\n");
}
