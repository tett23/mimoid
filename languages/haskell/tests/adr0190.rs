//! Root ADR 0190: exceptions of Haskell have the types and the messages of GHC.
//!
//! The expected output is that of GHC 9.14.1. GHC 9.10.3 differs only in the messages of a
//! derived `Enum`, which start with `toEnum{C}` instead of `Enum.toEnum{C}`.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)])
        .unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0190_i6_out_of_range_arguments_throw() {
    assert_prints(
        r#"module Main where

import Control.Exception (ErrorCall (..), catch, evaluate)
import Data.Char (chr, digitToInt, intToDigit, ord)
import qualified Data.Map as M
import Data.Maybe (fromJust)

data C = X | Y | Z deriving (Eq, Show, Enum, Bounded)
data One = One deriving (Show, Enum)
newtype I = I Int deriving (Show)

try' :: String -> a -> IO ()
try' name x =
  catch (evaluate x >> putStrLn (name ++ " a value")) (\(ErrorCall m) -> putStrLn (name ++ " " ++ m))

main :: IO ()
main = do
  print (map ord [chr 0, chr 0xD800, chr 0x10FFFF, toEnum 65, succ 'a', pred 'b', succ '\x10FFFE', pred '\1'])
  try' "chr -1" (chr (-1))
  try' "chr big" (chr 0x110000)
  try' "chr min" (chr minBound)
  try' "toEnum -1" (toEnum (-1) :: Char)
  try' "toEnum big" (toEnum 0x110000 :: Char)
  try' "succ" (succ (maxBound :: Char))
  try' "pred" (pred (minBound :: Char))
  try' "unit" (toEnum 1 :: ())
  try' "unit succ" (succ ())
  try' "unit pred" (pred ())
  try' "Bool" (toEnum 2 :: Bool)
  try' "Bool succ" (succ True)
  try' "Bool pred" (pred False)
  try' "Ordering" (toEnum 3 :: Ordering)
  try' "Ordering succ" (succ GT)
  try' "Ordering pred" (pred LT)
  print ((toEnum 0 :: (), succ False, pred True), (succ LT, pred GT), (toEnum 1 :: Bool, toEnum 2 :: Ordering))
  print [toEnum 0 :: C, toEnum 2 :: C, succ X, pred Z]
  try' "C 3" (toEnum 3 :: C)
  try' "C -1" (toEnum (-1) :: C)
  try' "C succ" (succ Z)
  try' "C pred" (pred X)
  try' "One succ" (succ One)
  try' "One 7" (toEnum 7 :: One)
  print (map ord (['\x10FFFD' ..] ++ ['\2', '\1' ..]), [take 3 ['a' ..], ['a', 'c' .. 'g']])
  print ([1, 2] !! 0, [1, 2] !! 1 :: Int)
  try' "!! 2" ([1, 2 :: Int] !! 2)
  try' "!! -1" ([1, 2 :: Int] !! (-1))
  try' "!! [] -1" (([] :: [Int]) !! (-1))
  print (take 3 (map (\i -> [1 ..] !! i) [0, 5, 100]) :: [Int])
  print (map digitToInt "09afAF", map intToDigit [0 .. 15])
  try' "digitToInt" (digitToInt 'z')
  try' "digitToInt'" (digitToInt '\'')
  try' "intToDigit 16" (intToDigit 16)
  try' "intToDigit -1" (intToDigit (-1))
  try' "fromJust" (fromJust (Nothing :: Maybe Int))
  try' "Map.!" (M.fromList [(1 :: Int, 'a')] M.! 2)
  try' "foldr1 Maybe" (foldr1 (+) (Nothing :: Maybe Int))
  try' "foldl1 Maybe" (foldl1 (+) (Nothing :: Maybe Int))
  print (foldr1 (-) (M.fromList [(1 :: Int, 5), (2, 3 :: Int)]), foldl1 (-) (Just (3 :: Int)))
  print (foldr1 (-) [10, 3, 2 :: Int], foldl1 (-) [10, 3, 2 :: Int], foldr1 (-) [7 :: Int])
  try' "foldr1" (foldr1 (+) ([] :: [Int]))
  try' "foldl1" (foldl1 (+) ([] :: [Int]))
  print (take 5 (cycle [1, 2 :: Int]))
  try' "cycle" (cycle ([] :: [Int]))
  print (length [chr (-1), chr 0x110000], fst ('a', succ (maxBound :: Char)))
"#,
        r#"[0,55296,1114111,65,98,97,1114111,0]
chr -1 Prelude.chr: bad argument: (-1)
chr big Prelude.chr: bad argument: 1114112
chr min Prelude.chr: bad argument: (-9223372036854775808)
toEnum -1 Prelude.chr: bad argument: (-1)
toEnum big Prelude.chr: bad argument: 1114112
succ Prelude.Enum.Char.succ: bad argument
pred Prelude.Enum.Char.pred: bad argument
unit Prelude.Enum.().toEnum: bad argument
unit succ Prelude.Enum.().succ: bad argument
unit pred Prelude.Enum.().pred: bad argument
Bool Prelude.Enum.Bool.toEnum: bad argument
Bool succ Prelude.Enum.Bool.succ: bad argument
Bool pred Prelude.Enum.Bool.pred: bad argument
Ordering Prelude.Enum.Ordering.toEnum: bad argument
Ordering succ Prelude.Enum.Ordering.succ: bad argument
Ordering pred Prelude.Enum.Ordering.pred: bad argument
(((),True,False),(EQ,EQ),(True,GT))
[X,Z,Y,Y]
C 3 Enum.toEnum{C}: tag (3) is outside of enumeration's range (0,2)
C -1 Enum.toEnum{C}: tag (-1) is outside of enumeration's range (0,2)
C succ Enum.succ{C}: tried to take `succ' of last tag in enumeration
C pred Enum.pred{C}: tried to take `pred' of first tag in enumeration
One succ Enum.succ{One}: tried to take `succ' of last tag in enumeration
One 7 Enum.toEnum{One}: tag (7) is outside of enumeration's range (0,0)
([1114109,1114110,1114111,2,1,0],["abc","aceg"])
(1,2)
!! 2 Prelude.!!: index too large
!! -1 Prelude.!!: negative index
!! [] -1 Prelude.!!: negative index
[1,6,101]
([0,9,10,15,10,15],"0123456789abcdef")
digitToInt Char.digitToInt: not a digit 'z'
digitToInt' Char.digitToInt: not a digit '\''
intToDigit 16 Char.intToDigit: not a digit 16
intToDigit -1 Char.intToDigit: not a digit -1
fromJust Maybe.fromJust: Nothing
Map.! Map.!: given key is not an element in the map
foldr1 Maybe foldr1: empty structure
foldl1 Maybe foldl1: empty structure
(2,3)
(9,5,7)
foldr1 Prelude.foldr1: empty list
foldl1 Prelude.foldl1: empty list
[1,2,1,2,1]
cycle Prelude.cycle: empty list
(2,'a')
"#,
    );
}
