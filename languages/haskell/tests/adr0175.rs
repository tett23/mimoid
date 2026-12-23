//! ADR 0175: the `Integer` of Haskell is exact and is a type other than `Int`. The expected
//! output is that of GHC 9.14.1 with `-O0`.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps,
    assert_e2e_without_and_with_optimization, assert_wasip1, assert_wasip1_fails,
};

fn assert_output(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

/// The message of the compile error of a module with the declarations `decls`.
fn compile_error(decls: &str) -> String {
    let src = format!("module Main where\n{decls}\nmain :: IO ()\nmain = return ()\n");
    match compile_program(&[SourceText::utf8("Main.hs", &src)]) {
        Ok(_) => panic!("compiled:\n{src}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn adr0175_i1_integer_operations_match_ghc() {
    assert_output(
        r#"module Main where

import Data.Ix

-- Read at run time, so that the compiler does not fold the operations.
values :: [Integer]
values =
  map read . words $
    "0 1 -1 7 -7 4611686018427387903 4611686018427387904 -4611686018427387904"
      ++ " -4611686018427387905 9223372036854775807 9223372036854775808 -9223372036854775808"
      ++ " 18446744073709551615 18446744073709551616 -18446744073709551617"
      ++ " 340282366920938463463374607431768211456 -123456789012345678901234567890"

t :: Integer
t = 2 ^ 64

-- The results are hashed as strings, one hash for each operation.
hash :: String -> Int
hash = foldl' (\h c -> (h * 131 + fromEnum c) `mod` 1000000007) 7

report :: Show b => String -> [b] -> IO ()
report op rs = putStrLn (op ++ " " ++ show (hash (concatMap (\r -> show r ++ ";") rs)))

main :: IO ()
main = do
  let ps = [(a, b) | a <- values, b <- values]
      ds = [(a, b) | (a, b) <- ps, b /= 0]
  report "+" [a + b | (a, b) <- ps]
  report "-" [a - b | (a, b) <- ps]
  report "*" [a * b | (a, b) <- ps]
  report "quotRem" [quotRem a b | (a, b) <- ds]
  report "quot rem" [(quot a b, rem a b) | (a, b) <- ds]
  report "divMod" [divMod a b | (a, b) <- ds]
  report "div mod" [(div a b, mod a b) | (a, b) <- ds]
  report "compare" [(compare a b, max a b, min a b) | (a, b) <- ps]
  report "order" [((a < b, a <= b), (a > b, a >= b), (a == b, a /= b)) | (a, b) <- ps]
  report "unary" [((negate a, abs a, signum a), (succ a, pred a)) | a <- values]
  print (product [1 .. 25] :: Integer)
  print (divMod (-t - 1) 10, quotRem (-t - 1) 10, divMod (t + 1) (-10))
  print ((6364136223846793005 ^ 2) `mod` (1000000007 :: Integer))
  print (quot (-(2 ^ 62)) (-1) :: Integer, quot (-(2 ^ 63)) (-1) :: Integer)
  print (gcd 0 0 :: Integer, gcd (-t) 6)
  print (gcd (-4) (-6) :: Integer, lcm 0 t, lcm (-4) 6 :: Integer)
  print (lcm t (t + 2), gcd t (3 * t))
  print (lcm 4 (-6) :: Int, gcd (-4) 0 :: Int)
  print (0 ^ 0 :: Integer, 2 ^ 4095 > (0 :: Integer), 3 ^ 100 :: Integer)
  print [[t, t - 1 .. t - 3], [t .. t - 1], [t .. t + 2], take 3 [t ..], take 3 [t, t - 5 ..]]
  print (index (t, t + 9) (t + 4), inRange (t, t + 9) (t + 10), range (t, t + 2))
"#,
        r#"+ 889434601
- 949508595
* 350885789
quotRem 64212086
quot rem 64212086
divMod 908946823
div mod 908946823
compare 491052030
order 997230137
unary 535590304
15511210043330985984000000
((-1844674407370955162,3),(-1844674407370955161,-7),(-1844674407370955162,-3))
250461885
(4611686018427387904,9223372036854775808)
(0,2)
(2,0,12)
(170141183460469231750134047789593657344,18446744073709551616)
(12,4)
(1,True,515377520732011331036461129765621272702107522001)
[[18446744073709551616,18446744073709551615,18446744073709551614,18446744073709551613],[],[18446744073709551616,18446744073709551617,18446744073709551618],[18446744073709551616,18446744073709551617,18446744073709551618],[18446744073709551616,18446744073709551611,18446744073709551606]]
(4,False,[18446744073709551616,18446744073709551617,18446744073709551618])
"#,
    );
}

#[test]
fn adr0175_i2_show_read_and_show_hex() {
    assert_output(
        r#"module Main where

import Numeric (readHex, showHex)

t :: Integer
t = 2 ^ 64

readsInteger :: String -> [(Integer, String)]
readsInteger = reads

main :: IO ()
main = do
  print [t, -t, t - 1, 10 ^ 18, 10 ^ 36 + 5, -4611686018427387905]
  putStrLn (showsPrec 7 (-t) "")
  putStrLn (showsPrec 6 (-t) "")
  print (Just (-t))
  print (map read ["0x1F", "(-5)", "- 5", "  12 ", "0o17", "0b101"] :: [Integer])
  print (read "123456789012345678901234567890" :: Integer)
  print (read "-0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF" :: Integer)
  print (read "000000000000000000000000000000000001000000000000000000000000000000000000" :: Integer)
  mapM_ (print . readsInteger) ["1e3", "1.5", "0x", "x", "(18446744073709551616) y", ""]
  putStrLn (showHex (t * t) "")
  putStrLn (showHex (t * 0xABCDEF + 0x123456789ABCDEF) " end")
  print (fst (head (readHex "fedcba98765432100123456789ABCDEF")) :: Integer)
"#,
        r#"[18446744073709551616,-18446744073709551616,18446744073709551615,1000000000000000000,1000000000000000000000000000000000005,-4611686018427387905]
(-18446744073709551616)
-18446744073709551616
Just (-18446744073709551616)
[31,-5,-5,12,15,5]
123456789012345678901234567890
-340282366920938463463374607431768211455
1000000000000000000000000000000000000
[]
[]
[(0,"x")]
[]
[(18446744073709551616," y")]
[]
100000000000000000000000000000000
abcdef0123456789abcdef end
338770000845734292516042252062085074415
"#,
    );
}

#[test]
fn adr0175_i3_equal_values_have_one_representation() {
    assert_output(
        r#"module Main where

-- 2^62 made in different ways. An immediate would never equal a heap value.
values :: [Integer]
values =
  [ 2 ^ 62
  , 4611686018427387904
  , fromInteger (4611686018427387903 + 1)
  , read "4611686018427387904"
  , 2305843009213693952 * 2
  , negate (-4611686018427387904)
  , 9223372036854775808 `div` 2
  , toInteger (4611686018427387904 :: Int)
  , fromIntegral (4611686018427387904 :: Word)
  ]

main :: IO ()
main = do
  print (and [x == y | x <- values, y <- values])
  print (and [x - 1 == y - 1 | x <- values, y <- values])
  print (and [x - 1 == 4611686018427387903 | x <- values])
  print (or [x == y + 1 | x <- values, y <- values])
  print (map (compare 4611686018427387903) values)
"#,
        r#"True
True
True
False
[LT,LT,LT,LT,LT,LT,LT,LT,LT]
"#,
    );
}

#[test]
fn adr0175_i4_literals_and_patterns_of_any_size() {
    assert_output(
        r#"module Main where

import Data.Word
import Numeric.Natural

f :: Num a => a
f = 14695981039346656037

negated :: Num a => a
negated = -9223372036854775809

name :: (Eq a, Num a) => a -> String
name 18446744073709551616 = "big"
name (-18446744073709551616) = "minus"
name 5 = "five"
name _ = "other"

newtype N = N Integer deriving Show

instance Num N where
  N a + N b = N (a + b)
  N a * N b = N (a * b)
  abs = id
  signum = id
  negate (N a) = N (negate a)
  fromInteger = N

main :: IO ()
main = do
  print [18446744073709551621, 9223372036854775808, 340282366920938463463374607431768211461 :: Int]
  print [-9223372036854775809, -340282366920938463463374607431768211461 :: Int]
  print (18446744073709551616 :: Word64, 0x1000000000000000FF :: Word8, -340282366920938463463374607431768211461 :: Word16)
  print (f :: Integer, f :: Int, f :: Double)
  print (negated :: Integer, negated :: Int, negated :: Double)
  print (18446744073709551616 :: Natural, 36893488147419103232 :: N)
  print (case (2 ^ 64 :: Integer) of { 18446744073709551616 -> "big"; _ -> "other" })
  print (case (5 :: Int) of { 18446744073709551621 -> "wrapped"; _ -> "other" })
  print (map name [2 ^ 64, negate (2 ^ 64), 5, 0 :: Integer])
  print (name (18446744073709551616 :: Double), name (5 :: Int))
  print (18446744073709551616 :: Double, 0x100000000000008000001 :: Double, 1267650600228229401496703205377 :: Float)
"#,
        r#"[5,-9223372036854775808,5]
[9223372036854775807,-5]
(0,255,65531)
(14695981039346656037,-3750763034362895579,1.4695981039346655e19)
(-9223372036854775809,9223372036854775807,-9.223372036854776e18)
(18446744073709551616,N 36893488147419103232)
"big"
"wrapped"
["big","minus","five","other"]
("big","five")
(1.8446744073709552e19,1.2089258196146294e24,1.2676506e30)
"#,
    );
}

#[test]
fn adr0175_i5_ambiguous_integers_default_to_integer() {
    assert_output(
        r#"module Main where

half :: Fractional a => a -> a
half x = x / 2

main :: IO ()
main = do
  print (9223372036854775807 + 1)
  print (2 ^ 64)
  print (product [1 .. 21])
  print (sum [2 ^ 62, 2 ^ 62, 2 ^ 62])
  print (toInteger (maxBound :: Int) + 1)
  print (let x = 10 in x * 10 ^ 30)
  print (half 3)
  print (length (show (3 ^ 200)))
"#,
        r#"9223372036854775808
18446744073709551616
51090942171709440000
13835058055282163712
9223372036854775808
10000000000000000000000000000000
1.5
96
"#,
    );
}

#[test]
fn adr0175_i6_conversions_match_ghc() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word

t :: Integer
t = 2 ^ 64

-- The conversions without the types, to compare with the direct ones.
convert :: (Integral a, Num b) => a -> b
convert = fromIntegral

wraps :: [Integer]
wraps = [t + 5, -t - 1, -t - 3, 2 ^ 63, 2 ^ 63 - 1, -(2 ^ 63), -(2 ^ 63) - 1, t * t + 200, 2 ^ 62, 40000]

-- Whether a direct conversion of every value agrees with the general one, and the values.
int :: [Int]
int = [0, 5, -1, 200, 40000, maxBound, minBound, 9007199254740993]

word :: [Word]
word = [0, 5, 200, maxBound, maxBound - 1, 2 ^ 63, 2 ^ 63 + 1025, 9007199254740993]

int8 :: [Int8]
int8 = [0, 5, -1, maxBound, minBound]

word8 :: [Word8]
word8 = [0, 5, 127, 128, 255]

int32 :: [Int32]
int32 = [0, 16777217, -16777217, maxBound, minBound]

word64 :: [Word64]
word64 = [0, 2 ^ 40 + 2 ^ 16 + 1, maxBound, 2 ^ 63 + 2 ^ 39 + 1]

main :: IO ()
main = do
  print (map fromInteger wraps :: [Int])
  print (map fromInteger wraps :: [Word])
  print (map fromInteger wraps :: [Int8])
  print (map fromInteger wraps :: [Word16])
  print (map fromIntegral wraps == (map fromInteger wraps :: [Int32]))
  print [fromIntegral x :: Integer | x <- int]
  print [fromIntegral x :: Word | x <- int]
  print [fromIntegral x :: Word8 | x <- int]
  print [fromIntegral x :: Int16 | x <- int]
  print [fromIntegral x :: Double | x <- int]
  print [fromIntegral x :: Float | x <- int]
  print [fromIntegral x :: Integer | x <- word]
  print [fromIntegral x :: Int | x <- word]
  print [fromIntegral x :: Double | x <- word]
  print [fromIntegral x :: Float | x <- word]
  print [fromIntegral x :: Word64 | x <- int8]
  print [fromIntegral x :: Word8 | x <- int8]
  print [fromIntegral x :: Integer | x <- word8]
  print [fromIntegral x :: Int8 | x <- word8]
  print [fromIntegral x :: Float | x <- int32]
  print [fromIntegral x :: Word16 | x <- int32]
  print [fromIntegral x :: Float | x <- word64]
  print [fromIntegral x :: Int32 | x <- word64]
  print
    [ [fromIntegral x :: Integer | x <- int] == map convert int
    , [fromIntegral x :: Word8 | x <- int] == map convert int
    , [fromIntegral x :: Double | x <- int] == map convert int
    , [fromIntegral x :: Float | x <- int] == map convert int
    , [fromIntegral x :: Int | x <- word] == map convert word
    , [fromIntegral x :: Double | x <- word] == map convert word
    , [fromIntegral x :: Float | x <- word] == map convert word
    , [fromIntegral x :: Word64 | x <- int8] == map convert int8
    , [fromIntegral x :: Int8 | x <- word8] == map convert word8
    , [fromIntegral x :: Float | x <- int32] == map convert int32
    , [fromIntegral x :: Float | x <- word64] == map convert word64
    , [fromIntegral x :: Int | x <- wraps] == map convert wraps
    , [fromIntegral x :: Double | x <- wraps] == map convert wraps
    ]
  print (map fromIntegral [t + 2048, t + 2049, t + 6144, -t - 2049] :: [Double])
  print (map fromInteger [2 ^ 1024 - 2 ^ 970 - 1, 2 ^ 1024 - 2 ^ 970, negate (2 ^ 1024)] :: [Double])
  print (fromIntegral (2 ^ 24 + 1 :: Integer) :: Float, fromInteger (2 ^ 60 + 2 ^ 36 + 1) :: Float)
  print (map fromInteger [2 ^ 128 - 2 ^ 103 - 1, 2 ^ 128 - 2 ^ 103] :: [Float])
  print (fromEnum (t + 5), toEnum (-7) :: Integer)
  print (fromRational (toRational (t + 2049)) :: Double, fromRational (toRational (maxBound :: Word)) :: Double)
"#,
        r#"[5,-1,-3,-9223372036854775808,9223372036854775807,-9223372036854775808,9223372036854775807,200,4611686018427387904,40000]
[5,18446744073709551615,18446744073709551613,9223372036854775808,9223372036854775807,9223372036854775808,9223372036854775807,200,4611686018427387904,40000]
[5,-1,-3,0,-1,0,-1,-56,0,64]
[5,65535,65533,0,65535,0,65535,200,0,40000]
True
[0,5,-1,200,40000,9223372036854775807,-9223372036854775808,9007199254740993]
[0,5,18446744073709551615,200,40000,9223372036854775807,9223372036854775808,9007199254740993]
[0,5,255,200,64,255,0,1]
[0,5,-1,200,-25536,-1,0,1]
[0.0,5.0,-1.0,200.0,40000.0,9.223372036854776e18,-9.223372036854776e18,9.007199254740992e15]
[0.0,5.0,-1.0,200.0,40000.0,9.223372e18,-9.223372e18,9.007199e15]
[0,5,200,18446744073709551615,18446744073709551614,9223372036854775808,9223372036854776833,9007199254740993]
[0,5,200,-1,-2,-9223372036854775808,-9223372036854774783,9007199254740993]
[0.0,5.0,200.0,1.8446744073709552e19,1.8446744073709552e19,9.223372036854776e18,9.223372036854778e18,9.007199254740992e15]
[0.0,5.0,200.0,1.8446744e19,1.8446744e19,9.223372e18,9.223372e18,9.007199e15]
[0,5,18446744073709551615,127,18446744073709551488]
[0,5,255,127,128]
[0,5,127,128,255]
[0,5,127,-128,-1]
[0.0,1.6777216e7,-1.6777216e7,2.1474836e9,-2.1474836e9]
[0,1,65535,65535,0]
[0.0,1.0995118e12,1.8446744e19,9.223373e18]
[0,65537,-1,1]
[True,True,True,True,True,True,True,True,True,True,True,True,True]
[1.8446744073709552e19,1.8446744073709556e19,1.844674407370956e19,-1.8446744073709556e19]
[1.7976931348623157e308,Infinity,-Infinity]
(1.6777216e7,1.1529216e18)
[3.4028235e38,Infinity]
(5,-7)
(1.8446744073709556e19,1.8446744073709552e19)
"#,
    );
}

#[test]
fn adr0175_i6_round_to_integer_keeps_large_values() {
    assert_output(
        r#"module Main where

import Data.Word

inf :: Double
inf = read "1" / read "0"

nan :: Double
nan = inf - inf

main :: IO ()
main = do
  print (map round [1.0e19, -1.0e30, 2.5, 3.5, -2.5, -0.5, 1.0e300 :: Double] :: [Integer])
  print (map round [4611686018427387904, 4611686018427387392, -4611686018427387904 :: Double] :: [Integer])
  print (map round [9223372036854775808, -9223372036854775808, 4503599627370497.5 :: Double] :: [Integer])
  print (round (3.0e38 :: Float) :: Integer, round (2.5 :: Float) :: Integer)
  print (round inf == (2 ^ 1024 :: Integer), round (-inf) == negate (2 ^ 1024 :: Integer))
  print (abs (round nan) == (3 * 2 ^ 1023 :: Integer))
  print (map round [1.0e19, -1.0e19, 9223372036854775808, 1.0e300, 2.5, -3.5 :: Double] :: [Int])
  print (map round [1.0e19, 300.5, -1 :: Double] :: [Word8])
  print (map round [1.0e19, 1.8446744073709549568e19 :: Double] :: [Word])
  print (round inf :: Int, round nan :: Int, round (-inf) :: Word)
"#,
        r#"[10000000000000000000,-1000000000000000019884624838656,2,4,-2,0,1000000000000000052504760255204420248704468581108159154915854115511802457988908195786371375080447864043704443832883878176942523235360430575644792184786706982848387200926575803737830233794788090059368953234970799945081119038967640880074652742780142494579258788820056842838115669472196386865459400540160]
[4611686018427387904,4611686018427387392,-4611686018427387904]
[9223372036854775808,-9223372036854775808,4503599627370498]
(300000000549775575777803994281145270272,2)
(True,True)
True
[-8446744073709551616,8446744073709551616,-9223372036854775808,0,2,-4]
[0,44,255]
[10000000000000000000,18446744073709549568]
(0,0,0)
"#,
    );
}

#[test]
fn adr0175_i7_bits_use_infinite_twos_complement() {
    assert_output(
        r#"module Main where

import Control.Exception
import Data.Bits

values :: [Integer]
values =
  map read . words $
    "0 1 -1 6 -6 4611686018427387903 4611686018427387904 -4611686018427387904"
      ++ " -4611686018427387905 1152921504606846976 18446744073709551615 -18446744073709551616"
      ++ " 340282366920938463463374607431768211456 -123456789012345678901234567890"

hash :: String -> Int
hash = foldl' (\h c -> (h * 131 + fromEnum c) `mod` 1000000007) 7

report :: Show b => String -> [b] -> IO ()
report op rs = putStrLn (op ++ " " ++ show (hash (concatMap (\r -> show r ++ ";") rs)))

err :: a -> IO ()
err x = catch (evaluate x >> putStrLn "a value") (\(ErrorCall m) -> putStrLn m)

main :: IO ()
main = do
  let ps = [(a, b) | a <- values, b <- values]
      ns = [(a, n) | a <- values, n <- [0, 1, 59, 60, 61, 62, 63, 64, 65, 127, 128, 200]]
  report ".&." [a .&. b | (a, b) <- ps]
  report ".|." [a .|. b | (a, b) <- ps]
  report "xor" [xor a b | (a, b) <- ps]
  report "shift" [((shiftL a n, shiftR a n), (shift a n, shift a (negate n)), (rotate a n, rotateR a n)) | (a, n) <- ns]
  report "bits" [((testBit a n, setBit a n), (clearBit a n, complementBit a n)) | (a, n) <- ns]
  print [(complement a, popCount a) | a <- values]
  print (bit 70 :: Integer, zeroBits :: Integer)
  print (bitSizeMaybe (1 :: Integer), isSigned (1 :: Integer))
  print (shiftR (-5) 100000 :: Integer, shiftR 5 100000 :: Integer, shiftL 0 (maxBound :: Int) :: Integer)
  print (testBit (-1 :: Integer) (-1), testBit (-1 :: Integer) 100000, testBit (1 :: Integer) 100000)
  print [testBit (x :: Integer) n | x <- [5, -5, 2 ^ 70, negate (2 ^ 70)], n <- [-1, -64, minBound]]
  print (popCount (-1 :: Integer), shiftL 1 70 :: Integer)
  err (shiftL (1 :: Integer) (-1))
  err (shiftR (1 :: Integer) (-1))
"#,
        r#".&. 361209931
.|. 13943424
xor 619040244
shift 428616758
bits 774256246
[(-1,0),(-2,1),(0,-1),(-7,2),(5,-2),(-4611686018427387904,62),(-4611686018427387905,1),(4611686018427387903,-1),(4611686018427387904,-2),(-1152921504606846977,1),(-18446744073709551616,64),(18446744073709551615,-1),(-340282366920938463463374607431768211457,1),(123456789012345678901234567889,-54)]
(1180591620717411303424,0)
(Nothing,True)
(-1,0,0)
(True,True,False)
[False,False,False,True,True,True,False,False,False,True,True,True]
(-1,1180591620717411303424)
arithmetic overflow
arithmetic overflow
"#,
    );
}

#[test]
fn adr0175_i10_double_powers_multiply_in_ghc_order() {
    assert_output(
        r#"module Main where

main :: IO ()
main = do
  print (map (1.1 ^) [0, 1, 2, 7, 13, 64 :: Int] :: [Double])
  print (1.1 ^ (13 :: Integer) :: Float, (-0.3) ^ (5 :: Int) :: Double)
  print (2 ^ (62 :: Int), 2 ^ (63 :: Int), 3 ^ (41 :: Int) :: Int)
  print (0 ^ (0 :: Int) :: Double, (undefined :: Integer) ^ (0 :: Int) == 1)
"#,
        r#"[1.0,1.1,1.2100000000000002,1.9487171000000012,3.452271214393103,445.7915684525922]
(3.4522722,-2.43e-3)
(4611686018427387904,9223372036854775808,-420491770248316829)
(1.0,True)
"#,
    );
}

#[test]
fn adr0175_i11_invalid_arguments_throw() {
    assert_output(
        r#"module Main where

import Control.Exception

t :: Integer
t = 2 ^ 64

try' :: Show a => a -> IO ()
try' x = print x `catch` (\(ErrorCall m) -> putStrLn m)

main :: IO ()
main = do
  try' (div t 0)
  try' (mod t 0)
  try' (quot 1 (0 :: Integer))
  try' (rem (-t) 0)
  try' (quotRem t 0)
  try' (divMod 0 (0 :: Integer))
  try' (2 ^ (-1 :: Int) :: Integer)
  try' (t ^ (-t))
  try' (1.5 ^ (-1 :: Int) :: Double)
  try' (fromEnum (div t 0))
"#,
        r#"divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
Negative exponent
Negative exponent
Negative exponent
divide by zero
"#,
    );
}

#[test]
fn adr0175_i12_integer_and_int_are_distinct() {
    assert_output(
        r#"module Main where

class Named a where
  name :: a -> String

instance Named Int where
  name _ = "Int"

instance Named Integer where
  name _ = "Integer"

instance Named a => Named [a] where
  name xs = "[" ++ name (head xs) ++ "]"

main :: IO ()
main = do
  putStrLn (name (1 :: Int))
  putStrLn (name (1 :: Integer))
  putStrLn (name [toInteger (1 :: Int)])
  putStrLn (name [fromInteger 1 :: Int])
"#,
        r#"Int
Integer
[Integer]
[Int]
"#,
    );
}

#[test]
fn adr0175_i1_integer_log2() {
    assert_output(
        r#"module Main where

import GHC.Num.Integer (integerLog2)

main :: IO ()
main = do
  let t = 2 ^ 64 :: Integer
  print (map integerLog2 [0, -5, 1, 2, 3, t - 1, t, t + 1, 2 ^ 4095, 2 ^ 1000 - 1, 2 ^ 62])
  print (and [integerLog2 (2 ^ k) == fromIntegral k && integerLog2 (2 ^ (k + 1) - 1) == fromIntegral k | k <- [0 .. 300 :: Int]])
"#,
        r#"[0,0,0,1,1,63,64,64,4095,999,62]
True
"#,
    );
}

#[test]
fn adr0175_i9_natural_never_goes_negative() {
    assert_output(
        r#"module Main where

import Control.Exception
import Data.Bits
import Data.Ix
import Numeric (readHex, showHex)
import Numeric.Natural

t :: Natural
t = 2 ^ 64

try' :: Show a => a -> IO ()
try' x = print x `catch` (\(ErrorCall m) -> putStrLn m)

main :: IO ()
main = do
  print [t, t - 1, t * t + 5, 0, signum t, signum 0, abs t, negate 0]
  print (Just t, showHex t "")
  print (read "36893488147419103232" :: Natural, read " (0x10) " :: Natural)
  print (fst (head (readHex "123456789abcdef0123")) :: Natural)
  print (compare t (t + 1), max t 3, [t < t, t <= t, t > t - 1, t == t, t /= t])
  print (quotRem (t * 10 + 3) t, divMod (t + 7) 10, (div t 3, mod t 1000))
  print (gcd (t * 6) (t * 4), lcm 4 6 :: Natural)
  print (succ t, pred t, (fromEnum (t - 2 ^ 63 - 1), toEnum 5 :: Natural))
  print (take 3 [t ..], [2 .. 5 :: Natural], [5 .. 2 :: Natural])
  print ([7, 5 ..] :: [Natural], [7, 4 .. 2] :: [Natural], take 3 [1, 3 ..] :: [Natural])
  print ([1, 4 .. 11] :: [Natural], length [t, t + 5 .. t + 21], [3, 5 .. 1] :: [Natural])
  print (range (t, t + 2), index (t, t + 9) (t + 4))
  print (inRange (t, t + 9) (t + 10), rangeSize (t, t + 9), rangeSize (t, 0))
  print [(t + 5) .&. 12, t .|. 1, xor (t + 5) t, shiftL t 3, shiftR t 60, shift t (-63)]
  print (rotate 4 (-1) :: Natural, rotateL 4 1 :: Natural, rotateR 4 1 :: Natural)
  print ([testBit t 64, testBit t 63, testBit (3 :: Natural) (-1)], popCount (t - 1))
  print [bit 70, setBit t 0, clearBit (t + 5) 2, clearBit t 5, complementBit t 64]
  print (bitSizeMaybe t, isSigned t, zeroBits :: Natural)
  print (fromIntegral t :: Integer, fromIntegral (t + 5) :: Int, fromIntegral t :: Double)
  print (fromIntegral (7 :: Int) :: Natural, fromIntegral (maxBound :: Word) :: Natural)
  print (round (2.5e20 :: Double) :: Natural, case t of { 18446744073709551616 -> "big"; _ -> "other" })
  try' (3 - 5 :: Natural)
  try' (pred 0 :: Natural)
  try' (negate t)
  try' (fromInteger (-1) :: Natural)
  try' (fromIntegral (-1 :: Int) :: Natural)
  try' (toEnum (-1) :: Natural)
  try' (fromEnum t)
  try' (read "-1" :: Natural)
  try' (round (-1 :: Double) :: Natural)
  try' (div t 0)
  try' (t `divMod` 0)
  try' (2 ^ (-1 :: Int) :: Natural)
  try' (complement t)
  try' (shiftL t (-1))
"#,
        r#"[18446744073709551616,18446744073709551615,340282366920938463463374607431768211461,0,1,0,18446744073709551616,0]
(Just 18446744073709551616,"10000000000000000")
(36893488147419103232,16)
5373003642731685151011
(LT,18446744073709551616,[False,True,True,True,False])
((10,3),(1844674407370955162,3),(6148914691236517205,616))
(36893488147419103232,12)
(18446744073709551617,18446744073709551615,(9223372036854775807,5))
([18446744073709551616,18446744073709551617,18446744073709551618],[2,3,4,5],[])
([7,5,3,1],[7,4],[1,3,5])
([1,4,7,10],5,[])
([18446744073709551616,18446744073709551617,18446744073709551618],4)
(False,10,0)
[4,18446744073709551617,5,147573952589676412928,16,2]
(2,8,2)
([True,False,False],64)
[1180591620717411303424,18446744073709551617,18446744073709551617,18446744073709551616,0]
(Nothing,False,0)
(18446744073709551616,5,1.8446744073709552e19)
(7,18446744073709551615)
(250000000000000000000,"big")
arithmetic underflow
arithmetic underflow
arithmetic underflow
arithmetic underflow
arithmetic underflow
toEnum: unexpected negative Int
fromEnum: out of Int range
Prelude.read: no parse
arithmetic underflow
divide by zero
divide by zero
Negative exponent
Bits.complement: Natural complement undefined
arithmetic overflow
"#,
    );
}

#[test]
fn adr0175_a3_valid_hex_of_peg_hs() {
    assert_output(
        r#"module Main where

import Data.Char (digitToInt)
import Data.Text (Text)
import qualified Data.Text as T

-- From peg-hs (packages/peg-grammar/src/Peg/Grammar/SelfHostedSupport.hs).
validHex :: Text -> Bool
validHex h = not (T.null h) && T.foldl' (\n d -> n * 16 + toInteger (digitToInt d)) 0 h <= (0x10FFFF :: Integer)

main :: IO ()
main = print (map (validHex . T.pack) ["10000000000000041", "10FFFF", "110000", "0", ""])
"#,
        r#"[False,True,False,True,False]
"#,
    );
}

#[test]
fn adr0175_a4_isqrt_of_golem() {
    assert_output(
        r#"module Main where

import Data.Bits (shiftL)
import GHC.Num.Integer (integerLog2)

-- From golem (modules/golem-numerals/src/Golem/Numerals/Number.hs).
isqrt :: Integer -> Integer
isqrt n
  | n < 2 = n
  | otherwise = go start
  where
    -- a power of 2 at least the root
    start = 1 `shiftL` (fromIntegral (integerLog2 n) `div` 2 + 1)
    go x =
      let y = (x + n `div` x) `div` 2
       in if y >= x then x else go y

main :: IO ()
main = do
  print (map isqrt [0 .. 40])
  print (and [r * r <= n && n < (r + 1) * (r + 1) | n <- [0 .. 1000], r <- [isqrt n]])
  print (sum (map isqrt [0 .. 1000]))
  print (isqrt (10 ^ 40), isqrt (10 ^ 40 - 1))
"#,
        r#"[0,1,1,1,2,2,2,2,2,3,3,3,3,3,3,3,4,4,4,4,4,4,4,4,4,5,5,5,5,5,5,5,5,5,5,5,6,6,6,6,6]
True
20615
(100000000000000000000,99999999999999999999)
"#,
    );
}

#[test]
fn adr0175_i8_overflow_stops_only_when_used() {
    // Not optimized as well, because an optimization may drop an unused computation.
    let unused = r#"module Main where

big :: Integer
big = read "2" ^ (4000 :: Int)

pick :: Bool -> Integer -> Integer
pick b x = if b then x * x else x

loop :: Int -> Integer -> Integer
loop n acc = if n <= 0 then acc else loop (n - 1) (big * big)

main :: IO ()
main = do
  print (fst (1 :: Int, (2 :: Integer) ^ (5000 :: Int)))
  print (pick False big == big)
  print (loop 0 7)
  let unused = big * big + 1
      f x = let y = x * x in if x > 0 then x - 1 else y
  print (f big == big - 1)
  print (length [unused, big + big * big, negate (big * big)])
"#;
    let expected = r#"1
True
7
True
3
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", unused)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
    assert_wasip1(&mods, expected);

    for used in [
        "2 ^ (4096 :: Int)",
        "shiftL 1 4096",
        "(2 ^ (4096 :: Int) - 1) + 1",
    ] {
        let used = used.replace("2 ^ (4096 :: Int) - 1", "(2 ^ (4095 :: Int) - 1) * 2 + 1");
        let src = format!(
            "module Main where\nimport Data.Bits\nmain :: IO ()\nmain = print ({used} > (0 :: Integer))\n"
        );
        let mods = compile_program(&[SourceText::utf8("Main.hs", &src)]).expect("compile");
        assert_e2e_wasm_and_native_traps(&mods, "");
        assert_wasip1_fails(&mods, "mimoid: runtime error 6: numeric overflow");
    }
}

/// The program that checks a part of the table that `fixtures/adr0175/Generate.hs` wrote with
/// GHC. It prints the number of lines, and the lines with a wrong result.
fn check_generated(part: usize) -> String {
    let results = include_str!("fixtures/adr0175/results.txt");
    let table = results
        .split("\n\n")
        .nth(part)
        .expect("a part of the table");
    include_str!("fixtures/adr0175/Check.hs").replace("@ROWS@", &table.replace('\n', "\\n"))
}

#[test]
fn adr0175_i1_generated_values_match_ghc() {
    assert_output(&check_generated(0), "400\n");
}

/// Up to 4095 bits. One pair takes seconds, so there are only four of them, and `wasm32-wasip1`,
/// whose code is that of the other wasm target, is left out.
#[test]
fn adr0175_i1_long_generated_values_match_ghc() {
    let src = check_generated(1);
    let mods = compile_program(&[SourceText::utf8("Main.hs", &src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "6\n");
}

#[test]
fn adr0175_i4_literals_beyond_the_range_are_rejected() {
    let beyond = format!("0x1{}", "0".repeat(1024));
    for decls in [
        format!("x :: Integer\nx = {beyond}"),
        format!("x :: Num a => a\nx = {beyond}"),
        format!("x :: Integer -> Int\nx {beyond} = 1\nx _ = 0"),
    ] {
        let e = compile_error(&decls);
        assert!(e.contains("3:5: ") || e.contains("3:3: "), "{e}");
        assert!(e.contains("less than 2^4096"), "{e}");
    }
    // The types that wrap take a literal of any size.
    assert_output(
        &format!("module Main where\nmain :: IO ()\nmain = print ({beyond} :: Int)\n"),
        "0\n",
    );
}

#[test]
fn adr0175_i12_integer_and_int_do_not_mix() {
    for decls in [
        "f :: Int -> Integer\nf x = x",
        "f :: Int -> Integer -> Int\nf x y = x + y",
    ] {
        let e = compile_error(decls);
        assert!(e.contains("Integer"), "{decls}: {e}");
    }
}
