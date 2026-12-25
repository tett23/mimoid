//! Root ADR 0221 stage 2b: the generalization of local bindings, the monomorphism
//! restriction, defaulting and ambiguous signatures.
//!
//! The expected output is that of GHC 9.10.3. The programs
//! that are errors here are errors there too.

use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn try_compile(src: &str) -> Result<HaskellCompileOutput, String> {
    let source = SourceText::utf8("Main.hs", src);
    compile_program_with_options(&[source], &HaskellCompileOptions::default())
}

fn assert_prints(src: &str, expected: &str) {
    let compiled = try_compile(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert_e2e_wasm_and_native(std::slice::from_ref(&compiled.core), expected);
}

fn assert_error(src: &str, message: &str) {
    let error = try_compile(src).err().unwrap_or_default();
    assert!(error.contains(message), "{src}\n{error}");
}

#[test]
fn adr0221_i4_local_bindings_are_generalized() {
    assert_prints(
        r#"module Main where

import Data.IORef
import System.IO.Unsafe (unsafePerformIO)

count :: IORef Int
count = unsafePerformIO (newIORef 0)
{-# NOINLINE count #-}

-- A local function with a constraint, at two types.
twoTypes :: (String, String)
twoTypes =
  let sh x = "<" ++ show x ++ ">"
      sum2 a b = sh (a + b)
   in (sum2 1 (2 :: Int), sum2 0.5 (1.5 :: Double))

-- Mutual recursion without signatures: both take the same dictionaries.
mutual :: (Bool, Bool, String)
mutual = (ev (10 :: Int), od (7 :: Integer), down 'c')
  where
    ev n = if n == 0 then True else od (n - 1)
    od n = if n == 0 then False else ev (n - 1)
    down c = show c

evenTop n = if n == 0 then "even" else oddTop (n - 1)
oddTop n = if n == 0 then "odd" else evenTop (n - 1)

-- A signature with a context, and a nested binding with the same name.
signed :: Int -> String
signed k = go k ++ go True ++ go "s"
  where
    go :: Show a => a -> String
    go x = inner x ++ inner [x]
      where
        inner :: Show b => b -> String
        inner y = show y ++ show x ++ ";"

-- The constraint has a variable from outside.
outside :: (Show a, Num a) => a -> (String, String)
outside a = (f 'x', f "y")
  where
    f z = show (a + 1) ++ show z

-- `Show [a]` is selected with a type variable; `Eq a` is not generalized.
member :: Eq a => a -> [a] -> [Bool]
member x xs = map same xs
  where
    same y = y == x

-- A local operator, and a local function as a value.
values :: ([String], [String])
values = (map f [1, 2 :: Int], map f [True] ++ [3 |> 4, 'a' |> 'b'])
  where
    f x = show x
    a |> b = show (b, a)

-- One type only: a value is computed once.
shared :: Int
shared = n + n + n
  where
    n = unsafePerformIO (modifyIORef count (+ 1) >> return 7)

pats :: (Int, Char, Bool)
pats = (f 1, f 'c', g True 'x')
  where
    (f, g) = (id, const)

recursive :: Integral a => a -> [a]
recursive n = go n
  where
    go 0 = []
    go k = let (q, r) = k `divMod` 10 in r : go q

main :: IO ()
main = do
  print twoTypes
  print mutual
  putStrLn (evenTop (4 :: Int) ++ oddTop (4 :: Integer))
  putStrLn (signed 3)
  print (outside (2 :: Int), outside (0.5 :: Double))
  print (member 'a' "banana")
  print values
  print shared
  readIORef count >>= print
  print pats
  print (recursive (123 :: Int), recursive (45 :: Integer))
"#,
        r#"("<3>","<2.0>")
(True,True,"'c'")
evenodd
33;[3]3;TrueTrue;[True]True;"s""s";["s"]"s";
(("3'x'","3\"y\""),("1.5'x'","1.5\"y\""))
[False,True,False,True,False,True]
(["1","2"],["True","(4,3)","('b','a')"])
21
1
(1,'c',True)
([3,2,1],[5,4])
"#,
    );
}

#[test]
fn adr0221_i4_no_monomorphism_restriction() {
    assert_prints(
        r#"{-# LANGUAGE NoMonomorphismRestriction #-}
module Main where

plus = (+)

(lo, hi) = (\r -> (r, [r, maxBound])) minBound

main :: IO ()
main = do
  print (plus 1 (2 :: Int), plus 0.5 (1 :: Double))
  print (lo :: Bool, hi :: [Bool])
  let n = 3
      sh = show
      (a, b) = (n + 1, fromIntegral (length "ab"))
  print (n :: Int, n :: Double)
  putStrLn (sh 'c' ++ sh [n :: Int])
  print (a :: Int, a :: Double)
  print (b :: Integer, b :: Double)
"#,
        r#"(3,1.5)
(False,[False,True])
(3,3.0)
'c'[3]
(4,4.0)
(2,2.0)
"#,
    );
}

#[test]
fn adr0221_i4_overloaded_strict_bindings_are_evaluated_at_their_uses() {
    assert_prints(
        r#"{-# LANGUAGE NoMonomorphismRestriction #-}
main :: IO ()
main = do
  let !x = error "boom" + 1
  let !y = 3
  print (y :: Int, y :: Double)
  print (x :: Int) `seq` print 1
"#,
        "(3,3.0)\n1\n",
    );
}

#[test]
fn adr0221_i4_mono_local_binds_generalizes_closed_bindings() {
    assert_prints(
        r#"{-# LANGUAGE MonoLocalBinds #-}
module Main where

-- Closed bindings are generalized.
closed :: Int -> (String, String)
closed _ = (sh 1, sh 'c')
  where
    sh x = wrap (show x)
    wrap s = "(" ++ s ++ ")"

-- The names of the arguments and of a lambda do not count.
shadow :: Char -> (Int, Bool)
shadow x = (i 1, i True)
  where
    i = \x -> x

-- A signature that takes no types from outside is closed, though its body is not.
signed :: Int -> (String, String)
signed k = (g 'a', g True)
  where
    h :: Show b => b -> String
    h y = show y ++ show k
    g z = h z

main :: IO ()
main = do
  print (closed 0)
  print (shadow 'q')
  print (signed 5)
"#,
        r#"("(1)","('c')")
(1,True)
("'a'5","True5")
"#,
    );
}

/// The code around a binding that is not generalized decides its types, also when they have
/// constraints.
#[test]
fn adr0221_i4_mono_local_binds_wait_for_the_types_of_the_uses() {
    assert_prints(
        r#"{-# LANGUAGE MonoLocalBinds #-}
{-# LANGUAGE FunctionalDependencies #-}
module Main where

limit :: Int -> Maybe Integer -> Maybe Int
limit k v = v >>= finish
  where
    finish n = if n > toInteger k then Nothing else Just (fromInteger n)

inPattern :: Int -> Maybe Integer -> Maybe Int
inPattern k (Just v) = finish v
  where
    finish n = if n > toInteger k then Nothing else Just (fromInteger n)
inPattern _ Nothing = Nothing

-- The constraints of `inner` are decided two levels outside.
nested :: Int -> Integer -> Double
nested k v = outer v
  where
    outer n = inner n
      where
        inner m = if m > toInteger k then 0 else fromInteger (m + n)

mutual :: Int -> Integer -> (Double, Double)
mutual k v = (up v, down v)
  where
    up n = if n > toInteger k then fromInteger n else down (n + 1)
    down n = if n < 0 then 0.5 else up (n + 1)

class Convert a b | a -> b where
  convert :: a -> b
instance Convert Int Double where
  convert n = fromIntegral n / 2

-- The type in the middle is in no type of `half`; the argument decides it.
half :: Bool -> Int -> String
half b n = shown n
  where
    shown x = if b then show (convert x + 1) else ""

-- Nothing decides the type, so it is the default one.
defaulted :: Int -> String
defaulted k = shown 3
  where
    shown n = show (n * 2) ++ show k

-- The use comes in a later binding of the same scope.
later :: Int -> Double
later k = total
  where
    scale n = if k > 0 then n * 2 else n
    total = scale (0.25 :: Double)

main :: IO ()
main = do
  print (limit 3 (Just 2), limit 3 (Just 4))
  print (inPattern 3 (Just 2))
  print (nested 3 2)
  print (mutual 3 1)
  putStrLn (half True 5)
  putStrLn (defaulted 1)
  print (later 1)
"#,
        r#"(Just 2,Nothing)
Just 2
4.0
(5.0,4.0)
3.5
61
0.5
"#,
    );
}

#[test]
fn adr0221_i4_extensions_that_imply_mono_local_binds() {
    let program = |extensions: &str| {
        format!(
            "{{-# LANGUAGE {extensions} #-}}
module Main where
f :: Int -> ((Int, Int), (Int, Char))
f x = let g y = (x, y) in (g 1, g 'a')
main :: IO ()
main = print (f 1)
"
        )
    };
    for on in [
        "MonoLocalBinds",
        "GADTs",
        "TypeFamilies",
        "TypeFamilyDependencies",
        "LinearTypes",
        "GHC2024",
        "NoMonoLocalBinds, GADTs",
        "GADTs, NoGADTs",
    ] {
        assert_error(&program(on), "type mismatch");
    }
    for off in ["GADTSyntax", "GADTs, NoMonoLocalBinds"] {
        assert!(try_compile(&program(off)).is_ok(), "{off}");
    }
}

#[test]
fn adr0221_i6_default_declaration() {
    assert_prints(
        r#"module Main where

default (Int, Float)

big = 2 ^ 63

third = 1 / 3

main :: IO ()
main = do
  print big
  print third
  print (7 / 2)
"#,
        r#"-9223372036854775808
0.33333334
3.5
"#,
    );
}

#[test]
fn adr0221_i6_default_with_overloaded_strings() {
    assert_prints(
        r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import Data.String (IsString (..))

newtype T = T String deriving (Show, Eq)

instance IsString T where
  fromString s = T (reverse s)

default (T)

main :: IO ()
main = print "abc"
"#,
        r#"T "cba"
"#,
    );
}

#[test]
fn adr0221_i6_standard_classes_allow_defaults() {
    assert_prints(
        r#"module Main where

import Data.Ix (Ix, inRange, range)

ixs :: Ix a => a -> a -> Int
ixs a b = length (range (a, b))

main :: IO ()
main = do
  print (ixs 1 4)
  print (inRange (1, 3) 2)
  print (fmap (+ 1) (Just 2), toEnum 65 == 'A')
  print (2 ^ 70, 1.5 + 2)
"#,
        r#"4
True
(Just 3,True)
(1180591620717411303424,3.5)
"#,
    );
}

#[test]
fn adr0221_i1_ambiguous_types_are_allowed_with_the_extension() {
    assert_prints(
        r#"{-# LANGUAGE AllowAmbiguousTypes #-}
f :: Show a => Int
f = 3
class C a where { c :: Int }
main :: IO ()
main = print 3
"#,
        r#"3
"#,
    );
}

#[test]
fn adr0221_i6_types_without_a_default_are_errors() {
    for (src, message) in [
        (
            r#"class C a where { c :: a -> Int }
instance C Integer where { c _ = 1 }
main :: IO ()
main = print (c 3)
"#,
            "ambiguous type variable",
        ),
        (
            r#"default ()
main :: IO ()
main = print 3
"#,
            "ambiguous type variable",
        ),
        (
            r#"main :: IO ()
main = print (show (read "3"))
"#,
            "ambiguous type variable",
        ),
        (
            r#"default (Int)
default (Integer)
main :: IO ()
main = print 3
"#,
            "multiple 'default' declarations",
        ),
        (
            r#"default (Bool)
main :: IO ()
main = print 3
"#,
            "the default type 'Bool' is not an instance of 'Num'",
        ),
    ] {
        assert_error(src, message);
    }
}

#[test]
fn adr0221_i1_ambiguous_signatures_are_errors() {
    for (src, message) in [
        (
            r#"f :: Show a => Int
f = 3
main :: IO ()
main = print 3
"#,
            "ambiguous type variable: the type of 'f'",
        ),
        (
            r#"class C a where { c :: Int }
main :: IO ()
main = print 3
"#,
            "ambiguous type variable: the type of 'c'",
        ),
    ] {
        assert_error(src, message);
    }
}

#[test]
fn adr0221_i5_restricted_bindings_have_one_type() {
    for (src, message) in [
        (
            r#"main :: IO ()
main = let n = 3 in print (n :: Int, n :: Double)
"#,
            "Double",
        ),
        (
            r#"main :: IO ()
main = print (let (f, _) = (show, ()) in (f 'c', f True))
"#,
            "Bool",
        ),
        (
            r#"{-# LANGUAGE MonoLocalBinds #-}
f :: Int -> (String, String)
f k = (g 1, g 'c') where g x = show x ++ show k
h y = (g 1, g 'c') where g x = const x y
main :: IO ()
main = print (f 1)
"#,
            "Num",
        ),
        (
            r#"f :: a -> a
g :: Int
(f, g) = (not, 3)
main :: IO ()
main = print g
"#,
            "signature",
        ),
        (
            r#"{-# LANGUAGE NoMonomorphismRestriction #-}
(lo, hi) = (minBound, maxBound)
main :: IO ()
main = print 3
"#,
            "ambiguous type variable: the type of 'hi'",
        ),
    ] {
        assert_error(src, message);
    }
}
