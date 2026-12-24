//! Root ADR 0183 section 8: existential constructors and the `where` form of `data`.
//!
//! The expected output is that of GHC 9.10.3. The programs that are errors here are errors
//! there too, except for a file that needs `GADTs`.

use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn try_compile(src: &str) -> Result<HaskellCompileOutput, String> {
    let source = SourceText::utf8("Main.hs", src);
    compile_program_with_options(&[source], &HaskellCompileOptions::default())
}

#[test]
fn adr0183_i8_existential_constructors() {
    let src = r#"module Main where

import qualified Data.Map as M

-- The two ways of writing the same type.
data S = forall a. Show a => S a | forall b. (Show b, Num b) => b :+ b | Plain Int

data S2 where
  S2 :: Show a => a -> S2
  Two, Pair :: (Show b, Num b) => b -> b -> S2
  Plain2 :: Int -> S2

showS :: S -> String
showS (S x) = show x
showS (x :+ y) = show (x + y)
showS (Plain n) = show n

showS2 :: S2 -> String
showS2 s = case s of
  S2 x -> show x
  Two x y -> show (x + y)
  Pair x y -> show (x * y)
  Plain2 n -> show n

-- An ordinary type in the `where` form, with other names for the parameters.
data T a b where
  { N :: T x y
  ; C :: !y -> T x y -> [x] -> T x y
  }
  deriving (Show, Eq)

data M a where
  Nil :: M a
  Cons :: a -> M a -> M a

toList :: M a -> [a]
toList Nil = []
toList (Cons x xs) = x : toList xs

-- Records: the hidden type is only in patterns, the others have selectors.
data R where
  R :: (Show s, Ord s) => { state :: s, step :: s -> s, label :: String } -> R

run :: Int -> R -> String
run n R {state = s, step = f, label = l} = l ++ show (maximum (take n (iterate f s)))

rename :: R -> R
rename r = r {label = label r ++ "!"}

-- A constraint on a parameter, a superclass, and a local function that captures the dictionary.
data D a = Ord a => D [a]

insertD :: a -> D a -> D a
insertD x (D xs) = D (go xs)
  where
    go [] = [x]
    go (y : ys) | x <= y = x : y : ys
                | otherwise = y : go ys

memberD :: a -> D a -> Bool
memberD x (D xs) = any (== x) xs

class Shape s where
  area :: s -> Double
  name :: s -> String
  name _ = "shape"

data Square = Square Double
data Circle = Circle Double

instance Shape Square where
  area (Square a) = a * a
  name _ = "square"

instance Shape Circle where
  area (Circle r) = 3 * r * r

data AnyShape = forall s. Shape s => AnyShape s

instance Shape AnyShape where
  area (AnyShape s) = area s
  name (AnyShape s) = name s

-- Stream fusion hides the state.
data Stream a = forall s. Stream (s -> Maybe (a, s)) s

unstream :: Stream a -> [a]
unstream (Stream next s0) = go s0
  where
    go s = case next s of
      Nothing -> []
      Just (a, s') -> a : go s'

mapS :: (a -> b) -> Stream a -> Stream b
mapS f (Stream next s0) = Stream next' s0
  where
    next' s = fmap (\(a, s') -> (f a, s')) (next s)

main :: IO ()
main = do
  mapM_ (putStrLn . showS) [S 'a', S [True], (1 :: Int) :+ 2, 0.5 :+ (1 :: Double), Plain 3]
  mapM_ (putStrLn . showS2) [S2 "x", Two 1 (2 :: Int), Pair 3 (4 :: Integer), Plain2 5]
  print (C 'a' N [True], N == (N :: T Int Int))
  print (toList (Cons 1 (Cons 2 Nil)))
  putStrLn (run 5 (rename (R {state = 1 :: Int, step = (* 2), label = "r"})))
  putStrLn (run 3 (R 'a' succ "c"))
  let d = foldr insertD (D []) [3, 1, 2 :: Int]
  case d of D xs -> print xs
  print (memberD 2 d, memberD 5 d)
  mapM_ (\(AnyShape s) -> putStrLn (name s ++ " " ++ show (area s))) [AnyShape (Square 2), AnyShape (AnyShape (Circle 1))]
  print [show x | S2 x <- [S2 'q', Plain2 1, S2 (Just 2)]]
  print (unstream (mapS (+ 1) (Stream (\n -> if n > 3 then Nothing else Just (n, n + 1)) 0)))
  S y <- pure (S (M.fromList [(1, 'z')]))
  print y
  let g s | S x <- s, t <- show x = t | otherwise = "-"
  putStrLn (g (S 1.5) ++ g (Plain 1))
"#;
    let compiled = try_compile(src).unwrap_or_else(|e| panic!("{e}"));
    let expected = r#"'a'
[True]
3
1.5
3
"x"
3
12
5
(C 'a' N [True],True)
[1,2]
r!16
c'c'
[1,2,3]
(True,False)
square 4.0
shape 3.0
["'q'","Just 2"]
[1,2,3,4]
fromList [(1,'z')]
1.5-
"#;
    assert_e2e_wasm_and_native(std::slice::from_ref(&compiled.core), expected);
}

#[test]
fn adr0183_i8_hidden_types_do_not_escape() {
    for (src, message) in [
        (
            r#"data S = forall a. Show a => S a
f (S a) = a
main :: IO ()
main = print 1
"#,
            "would escape its scope",
        ),
        (
            r#"data S = forall a. Show a => S a
f :: S -> String
f s = let S a = s in show a
main :: IO ()
main = print 1
"#,
            "a pattern binding cannot match a constructor with type variables",
        ),
        (
            r#"data S = forall a. S a
f :: S -> String
f (S a) = show a
main :: IO ()
main = print 1
"#,
            "could not deduce 'Show",
        ),
        (
            r#"newtype S = forall a. Show a => S a
main :: IO ()
main = print 1
"#,
            "the constructor 'S' of a newtype cannot have type variables",
        ),
        (
            r#"data S = forall a. S { field :: a, other :: Int }
f s = field s
main :: IO ()
main = print 1
"#,
            "field",
        ),
        (
            r#"data S = forall a. Show a => S a deriving Show
main :: IO ()
main = print 1
"#,
            "cannot derive an instance for 'S'",
        ),
        (
            r#"data S = forall a. S a
f x (S a) = [x, a]
main :: IO ()
main = print 1
"#,
            "would escape its scope",
        ),
        (
            r#"data S = forall a. S a
g = \(S a) -> a
main :: IO ()
main = print 1
"#,
            "would escape its scope",
        ),
        (
            r#"data S = forall a. Show a => S Int
main :: IO ()
main = print 1
"#,
            "ambiguous type variable: the type of 'S'",
        ),
        (
            r#"data S = forall a. S a
f :: S -> Int
f ~(S a) = 1
main :: IO ()
main = print 1
"#,
            "a lazy pattern cannot match a constructor with type variables",
        ),
        (
            r#"f :: Int -> Int
f x = 1 where
  g y = h y
    where h :: a -> a
          h z = y
main :: IO ()
main = print 1
"#,
            "would escape its scope",
        ),
    ] {
        let error = try_compile(src).err().unwrap_or_default();
        assert!(error.contains(message), "{src}\n{error}");
    }
}

#[test]
fn adr0183_i9_refined_results_need_gadts() {
    let main = "main :: IO ()\nmain = print 1\n";
    for (con, message) in [
        (
            "I :: Int -> E Int Bool",
            "constructor I refines the result type to E Int Bool, which needs GADTs; GADTs is not supported (ADR 0183)",
        ),
        (
            "D :: a -> E a a",
            "constructor D refines the result type to E a a, which needs GADTs; GADTs is not supported (ADR 0183)",
        ),
        (
            "M :: a -> Maybe a",
            "constructor 'M' returns 'Maybe a', which is not the type 'E' with its 2 parameters",
        ),
    ] {
        let error = try_compile(&format!("data E a b where\n  {con}\n{main}")).err();
        let error = error.unwrap_or_default();
        assert!(error.contains(message), "{con}\n{error}");
    }
}

#[test]
fn adr0183_i8_interface_marks_existential_constructors() {
    let lib = "module Lib where\n\ndata S = forall a. Show a => S a | P Int\n";
    let source = SourceText::utf8("Lib.hs", lib);
    let out = compile_program_with_options(&[source], &HaskellCompileOptions::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let marks: Vec<(String, bool)> = out
        .interface
        .data_types
        .iter()
        .flat_map(|d| &d.constructors)
        .map(|c| (c.name.clone(), c.is_existential))
        .collect();
    assert_eq!(marks, [("S".to_owned(), true), ("P".to_owned(), false)]);
}
