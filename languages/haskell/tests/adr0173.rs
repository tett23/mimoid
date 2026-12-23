//! ADR 0173: the fixed-width integers of Haskell are types of their own, which wrap at their
//! width. The expected output is that of GHC 9.14.1 with `-O0`.

use mimoid_hs::program::{HaskellCompileOptions, compile_program, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1};

fn assert_output(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

/// The message of the compile error of a module with the declarations `decls`.
fn compile_error(decls: &str) -> String {
    let src = format!(
        "module Main where\nimport Data.Int\nimport Data.Word\n{decls}\nmain :: IO ()\nmain = return ()\n"
    );
    match compile_program(&[SourceText::utf8("Main.hs", &src)]) {
        Ok(_) => panic!("compiled:\n{src}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn adr0173_i1_operations_match_ghc() {
    assert_output(
        r#"module Main where

import Data.Bits
import Data.Int
import Data.Word

-- Every operation on all pairs of the ends of the range, their neighbors, 0, 1, and -1.
-- The results are hashed as strings, one hash for each type and operation.
hash :: String -> Int
hash = foldl' (\h c -> (h * 131 + fromEnum c) `mod` 1000000007) 7

report :: Show b => String -> String -> [b] -> IO ()
report ty op rs = putStrLn (ty ++ " " ++ op ++ " " ++ show (hash (concatMap (\r -> show r ++ ";") rs)))

divides :: (Bounded a, Integral a) => a -> a -> Bool
divides a b = b /= 0 && not (a == minBound && a < 0 && b == negate 1)

run :: (Bounded a, FiniteBits a, Integral a, Show a) => String -> a -> IO ()
run ty z = do
  let vs = [minBound, minBound + 1, z, 1, negate 1, maxBound - 1, maxBound]
      ps = [(a, b) | a <- vs, b <- vs]
      ds = [(a, b) | (a, b) <- ps, divides a b]
      ns = [0, 1, 3, finiteBitSize z - 1, finiteBitSize z, finiteBitSize z + 1, 200]
      ss = [(a, n) | a <- vs, n <- ns]
      rs = [(a, n) | a <- vs, n <- ns ++ map negate ns]
  report ty "+-*" [(a + b, a - b, a * b) | (a, b) <- ps]
  report ty "neg abs signum" [(negate a, abs a, signum a) | a <- vs]
  report ty "quotRem" [(quotRem a b, quot a b, rem a b) | (a, b) <- ds]
  report ty "divMod" [(divMod a b, div a b, mod a b) | (a, b) <- ds]
  report ty "rem -1" [(rem a b, mod a b) | (a, b) <- ps, b == negate 1]
  report ty "compare" [(compare a b, [a < b, a <= b, a > b], [a >= b, a == b, a /= b]) | (a, b) <- ps]
  report ty "max min" [(max a b, min a b) | (a, b) <- ps]
  report ty "and or xor" [(a .&. b, a .|. b, xor a b) | (a, b) <- ps]
  report ty "complement" [complement a | a <- zeroBits : vs]
  report ty "shiftL shiftR" [(shiftL a n, shiftR a n) | (a, n) <- ss]
  report ty "unsafeShift" [(unsafeShiftL a n, unsafeShiftR a n) | (a, n) <- ss, n < finiteBitSize z]
  report ty "shift rotate" [(shift a n, rotate a n) | (a, n) <- rs]
  report ty "rotateL rotateR" [(rotateL a n, rotateR a n) | (a, n) <- rs]
  report ty "bits" [([setBit a n, clearBit a n, complementBit a n], testBit a n) | (a, n) <- ss]
  report ty "bit" [bit n `asTypeOf` z | n <- ns]
  report ty "count" [(popCount a, countLeadingZeros a, countTrailingZeros a) | a <- vs]
  print (finiteBitSize z, bitSizeMaybe z, isSigned z)

main :: IO ()
main = do
  run "Word8" (0 :: Word8)
  run "Word16" (0 :: Word16)
  run "Word32" (0 :: Word32)
  run "Word64" (0 :: Word64)
  run "Word" (0 :: Word)
  run "Int8" (0 :: Int8)
  run "Int16" (0 :: Int16)
  run "Int32" (0 :: Int32)
  run "Int64" (0 :: Int64)
  run "Int" (0 :: Int)
"#,
        r#"Word8 +-* 328553939
Word8 neg abs signum 117589028
Word8 quotRem 742879860
Word8 divMod 742879860
Word8 rem -1 796407960
Word8 compare 200159371
Word8 max min 999298
Word8 and or xor 101550320
Word8 complement 378543463
Word8 shiftL shiftR 116469372
Word8 unsafeShift 943969367
Word8 shift rotate 867796976
Word8 rotateL rotateR 423263911
Word8 bits 11411489
Word8 bit 50186570
Word8 count 988139129
(8,Just 8,False)
Word16 +-* 836972164
Word16 neg abs signum 588091680
Word16 quotRem 439543778
Word16 divMod 439543778
Word16 rem -1 855699897
Word16 compare 200159371
Word16 max min 303526296
Word16 and or xor 705581524
Word16 complement 10775445
Word16 shiftL shiftR 24869323
Word16 unsafeShift 375978060
Word16 shift rotate 281613023
Word16 rotateL rotateR 819788908
Word16 bits 453167946
Word16 bit 952087287
Word16 count 639224432
(16,Just 16,False)
Word32 +-* 830358353
Word32 neg abs signum 950271693
Word32 quotRem 174373922
Word32 divMod 174373922
Word32 rem -1 96391017
Word32 compare 200159371
Word32 max min 772488353
Word32 and or xor 776512858
Word32 complement 786080683
Word32 shiftL shiftR 289550767
Word32 unsafeShift 785514331
Word32 shift rotate 273831533
Word32 rotateL rotateR 547693674
Word32 bits 163836677
Word32 bit 89348954
Word32 count 779805936
(32,Just 32,False)
Word64 +-* 453414689
Word64 neg abs signum 775789674
Word64 quotRem 879255495
Word64 divMod 879255495
Word64 rem -1 860638814
Word64 compare 200159371
Word64 max min 692911890
Word64 and or xor 166428162
Word64 complement 938177968
Word64 shiftL shiftR 855008304
Word64 unsafeShift 316312813
Word64 shift rotate 86255209
Word64 rotateL rotateR 195625059
Word64 bits 19116064
Word64 bit 714075443
Word64 count 514417150
(64,Just 64,False)
Word +-* 453414689
Word neg abs signum 775789674
Word quotRem 879255495
Word divMod 879255495
Word rem -1 860638814
Word compare 200159371
Word max min 692911890
Word and or xor 166428162
Word complement 938177968
Word shiftL shiftR 855008304
Word unsafeShift 316312813
Word shift rotate 86255209
Word rotateL rotateR 195625059
Word bits 19116064
Word bit 714075443
Word count 514417150
(64,Just 64,False)
Int8 +-* 86740133
Int8 neg abs signum 458540187
Int8 quotRem 357920799
Int8 divMod 344294883
Int8 rem -1 816804180
Int8 compare 311016410
Int8 max min 667828836
Int8 and or xor 603337995
Int8 complement 527751862
Int8 shiftL shiftR 161162703
Int8 unsafeShift 567848295
Int8 shift rotate 566972821
Int8 rotateL rotateR 586724704
Int8 bits 308469789
Int8 bit 619732843
Int8 count 642609618
(8,Just 8,True)
Int16 +-* 55236185
Int16 neg abs signum 469586186
Int16 quotRem 497381234
Int16 divMod 915223869
Int16 rem -1 816804180
Int16 compare 311016410
Int16 max min 550652923
Int16 and or xor 779331495
Int16 complement 65838536
Int16 shiftL shiftR 214463656
Int16 unsafeShift 847517368
Int16 shift rotate 486204669
Int16 rotateL rotateR 269945917
Int16 bits 20760590
Int16 bit 935609822
Int16 count 76815844
(16,Just 16,True)
Int32 +-* 206536863
Int32 neg abs signum 293974088
Int32 quotRem 924632019
Int32 divMod 664063386
Int32 rem -1 816804180
Int32 compare 311016410
Int32 max min 304734406
Int32 and or xor 917589737
Int32 complement 778829498
Int32 shiftL shiftR 246713598
Int32 unsafeShift 139914567
Int32 shift rotate 21980212
Int32 rotateL rotateR 589953852
Int32 bits 115486803
Int32 bit 96979541
Int32 count 341714547
(32,Just 32,True)
Int64 +-* 873530500
Int64 neg abs signum 742467297
Int64 quotRem 170085881
Int64 divMod 242947324
Int64 rem -1 816804180
Int64 compare 311016410
Int64 max min 356734352
Int64 and or xor 634387405
Int64 complement 457092505
Int64 shiftL shiftR 176161094
Int64 unsafeShift 543733666
Int64 shift rotate 11361952
Int64 rotateL rotateR 942167263
Int64 bits 631754661
Int64 bit 241005206
Int64 count 193012945
(64,Just 64,True)
Int +-* 873530500
Int neg abs signum 742467297
Int quotRem 170085881
Int divMod 242947324
Int rem -1 816804180
Int compare 311016410
Int max min 356734352
Int and or xor 634387405
Int complement 457092505
Int shiftL shiftR 176161094
Int unsafeShift 543733666
Int shift rotate 11361952
Int rotateL rotateR 942167263
Int bits 631754661
Int bit 241005206
Int count 193012945
(64,Just 64,True)
"#,
    );
    assert_output(
        r#"module Main where

import Control.Exception
import Data.Bits
import Data.Int
import Data.Word

err :: a -> IO ()
err x = catch (evaluate x >> putStrLn "a value") (\(ErrorCall m) -> putStrLn m)

main :: IO ()
main = do
  print [(255 :: Word8) + 1, 0 - 1, 16 * 16]
  print [(127 :: Int8) + 1, negate minBound, abs minBound]
  print (divMod (minBound :: Int8) 3, quotRem (minBound :: Int8) 3)
  print ((maxBound :: Word64) `div` 10, (maxBound :: Word64) `mod` 10)
  print ((-1 :: Word64) < 1, shiftR (-1 :: Word64) 60)
  print (rotateL (fromIntegral (0x81 :: Int) :: Int8) 1, rotateL (0x81 :: Word8) (-1))
  print (popCount (-1 :: Int16), countLeadingZeros (1 :: Word8), countTrailingZeros (0 :: Word32))
  print (unsafeShiftL (255 :: Word8) 1, unsafeShiftL (64 :: Int8) 1)
  print (countLeadingZeros (-1 :: Int8), popCount (-1 :: Int8), popCount (minBound :: Int8))
  print (rotateL (minBound :: Int8) 1, rotateR (1 :: Int8) 1)
  print (bit 7 :: Int8, clearBit (-1 :: Int8) 7, setBit (0 :: Word8) 8)
  print (testBit (-1 :: Int8) 7, testBit (-1 :: Int8) 8)
  print (complement (0 :: Word16), shift (1 :: Word8) (-1), rotate (1 :: Word8) (-1))
  print (signum (minBound :: Int8), signum (maxBound :: Word64))
  print (sum [200, 100] :: Word8, product [16, 17] :: Word8)
  print (byteSwap16 0x1234 == 0x3412, byteSwap32 0x12345678 == 0x78563412)
  print (byteSwap64 0x0123456789abcdef == 0xefcdab8967452301)
  err (shiftL (1 :: Word8) (-1))
  err (shiftR (1 :: Int) (-1))
  err (bit (-1) :: Int8)
  err (setBit (1 :: Word64) (-1))
  err (clearBit (1 :: Int32) (-1))
  err (complementBit (1 :: Word) (-1))
  err (testBit (1 :: Int8) (-1))
"#,
        r#"[0,255,0]
[-128,-128,-128]
((-43,1),(-42,-2))
(1844674407370955161,5)
(False,15)
(3,192)
(16,7,32)
(254,-128)
(0,8,1)
(1,-128)
(-128,127,0)
(True,False)
(65535,0,128)
(-1,1)
(44,16)
(True,True)
True
arithmetic overflow
arithmetic overflow
arithmetic overflow
arithmetic overflow
arithmetic overflow
arithmetic overflow
arithmetic overflow
"#,
    );
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 1_099_511_628_211;

fn checksum(results: impl Iterator<Item = i64>) -> u64 {
    results
        .flat_map(i64::to_le_bytes)
        .fold(FNV_START, |h, b| (h ^ u64::from(b)).wrapping_mul(FNV_PRIME))
}

/// The results of `f` on all pairs of values from the least to the greatest, the left
/// argument first.
macro_rules! all_pairs {
    ($ty:ty, $f:expr) => {
        (<$ty>::MIN..=<$ty>::MAX).flat_map(|a| (<$ty>::MIN..=<$ty>::MAX).map(move |b| $f(a, b)))
    };
}

/// The operations on one type and their checksums. A division by zero counts as 1000, and
/// a quotient that does not fit as 1001.
macro_rules! checksums {
    ($ty:ident, $name:literal) => {{
        let ops: [(&str, fn($ty, $ty) -> i64); 13] = [
            ("+", |a, b| i64::from(a.wrapping_add(b))),
            ("-", |a, b| i64::from(a.wrapping_sub(b))),
            ("*", |a, b| i64::from(a.wrapping_mul(b))),
            (".&.", |a, b| i64::from(a & b)),
            (".|.", |a, b| i64::from(a | b)),
            ("xor", |a, b| i64::from(a ^ b)),
            ("quot", |a, b| match b {
                0 => 1000,
                _ => a.checked_div(b).map_or(1001, i64::from),
            }),
            ("rem", |a, b| match b {
                0 => 1000,
                _ => i64::from(a.wrapping_rem(b)),
            }),
            ("div", |a, b| match b {
                0 => 1000,
                _ if a.checked_div(b).is_none() => 1001,
                _ => {
                    i64::from(a).div_euclid(i64::from(b))
                        - i64::from(floors_lower(a.into(), b.into()))
                }
            }),
            ("mod", |a, b| match b {
                0 => 1000,
                _ => {
                    let (a, b) = (i64::from(a), i64::from(b));
                    (a % b + b) % b
                }
            }),
            ("==", |a, b| i64::from(a == b)),
            ("<", |a, b| i64::from(a < b)),
            ("<=", |a, b| i64::from(a <= b)),
        ];
        ops.map(|(op, f)| format!("{} {op} {:016x}\n", $name, checksum(all_pairs!($ty, f))))
            .concat()
    }};
}

/// Whether the floored quotient is one less than the Euclidean one: the divisor is negative
/// and does not divide the dividend.
fn floors_lower(a: i64, b: i64) -> bool {
    b < 0 && a % b != 0
}

#[test]
fn adr0173_i1_word8_and_int8_checksums_match_ghc_for_all_pairs() {
    let ghc = r#"Word8 + 7bf1c25465b82325
Word8 - a485f20e0e382325
Word8 * cdb2b4ac81487325
Word8 .&. 3345dcf2d4d8a325
Word8 .|. 12bd90c2fca12325
Word8 xor 64729acf665a2325
Word8 quot 6830b5bd0bc81fad
Word8 rem b1e3b4258a5f0b87
Word8 div 6830b5bd0bc81fad
Word8 mod b1e3b4258a5f0b87
Word8 == 62c67ea9f76d1325
Word8 < ffa086ee0e312325
Word8 <= 48cb23975aec1325
Int8 + 514d18c365b88b25
Int8 - ea4ffa1aa8c17f25
Int8 * 4684558768cc9725
Int8 .&. 8a7ec2d69c2bc525
Int8 .|. 2ed2bf31c2f59b25
Int8 xor 5c2874a5ad082325
Int8 quot 84606e9836f4ed5b
Int8 rem a21192f15174cbea
Int8 div c187c02dec2d5a87
Int8 mod af332c32521a5e20
Int8 == 62c67ea9f76d1325
Int8 < ffa086ee0e312325
Int8 <= 48cb23975aec1325
"#;
    let expected = checksums!(u8, "Word8") + &checksums!(i8, "Int8");
    assert_eq!(
        expected, ghc,
        "the calculation of Rust and the table of GHC"
    );
    assert_output(
        r#"module Main where

import Data.Bits (shiftR, xor, (.&.), (.|.))
import Data.Int (Int8)
import Data.Word (Word8)
import Numeric (showHex)

-- FNV-1a of the eight bytes of each result, in Int.
step :: Int -> Int -> Int
step h x = go 0 x h
  where
    go :: Int -> Int -> Int -> Int
    go k v acc =
      if k == 8
        then acc
        else let acc' = (acc `xor` (v .&. 255)) * 1099511628211 in acc' `seq` go (k + 1) (shiftR v 8) acc'

start :: Int
start = -3750763034362895579

unsigned :: Int -> String
unsigned h = showHex (shiftR h 32 .&. 0xffffffff) (pad (showHex (h .&. 0xffffffff) ""))
  where
    pad s = replicate (8 - length s) '0' ++ s

word8 :: String -> (Word8 -> Word8 -> Int) -> IO ()
word8 name f = putStrLn ("Word8 " ++ name ++ " " ++ unsigned (outer 0 start))
  where
    outer :: Int -> Int -> Int
    outer a h = if a > 255 then h else outer (a + 1) (inner (fromIntegral a) 0 h)
    inner :: Word8 -> Int -> Int -> Int
    inner a b h = if b > 255 then h else let h' = step h (f a (fromIntegral b)) in h' `seq` inner a (b + 1) h'

int8 :: String -> (Int8 -> Int8 -> Int) -> IO ()
int8 name f = putStrLn ("Int8 " ++ name ++ " " ++ unsigned (outer (-128) start))
  where
    outer :: Int -> Int -> Int
    outer a h = if a > 127 then h else outer (a + 1) (inner (fromIntegral a) (-128) h)
    inner :: Int8 -> Int -> Int -> Int
    inner a b h = if b > 127 then h else let h' = step h (f a (fromIntegral b)) in h' `seq` inner a (b + 1) h'

truth :: Bool -> Int
truth b = if b then 1 else 0

main :: IO ()
main = do
  word8 "+" (\a b -> fromIntegral (a + b))
  word8 "-" (\a b -> fromIntegral (a - b))
  word8 "*" (\a b -> fromIntegral (a * b))
  word8 ".&." (\a b -> fromIntegral (a .&. b))
  word8 ".|." (\a b -> fromIntegral (a .|. b))
  word8 "xor" (\a b -> fromIntegral (a `xor` b))
  word8 "quot" (\a b -> if b == 0 then 1000 else fromIntegral (a `quot` b))
  word8 "rem" (\a b -> if b == 0 then 1000 else fromIntegral (a `rem` b))
  word8 "div" (\a b -> if b == 0 then 1000 else fromIntegral (a `div` b))
  word8 "mod" (\a b -> if b == 0 then 1000 else fromIntegral (a `mod` b))
  word8 "==" (\a b -> truth (a == b))
  word8 "<" (\a b -> truth (a < b))
  word8 "<=" (\a b -> truth (a <= b))
  int8 "+" (\a b -> fromIntegral (a + b))
  int8 "-" (\a b -> fromIntegral (a - b))
  int8 "*" (\a b -> fromIntegral (a * b))
  int8 ".&." (\a b -> fromIntegral (a .&. b))
  int8 ".|." (\a b -> fromIntegral (a .|. b))
  int8 "xor" (\a b -> fromIntegral (a `xor` b))
  int8 "quot" (\a b -> if b == 0 then 1000 else if a == -128 && b == -1 then 1001 else fromIntegral (a `quot` b))
  int8 "rem" (\a b -> if b == 0 then 1000 else fromIntegral (a `rem` b))
  int8 "div" (\a b -> if b == 0 then 1000 else if a == -128 && b == -1 then 1001 else fromIntegral (a `div` b))
  int8 "mod" (\a b -> if b == 0 then 1000 else fromIntegral (a `mod` b))
  int8 "==" (\a b -> truth (a == b))
  int8 "<" (\a b -> truth (a < b))
  int8 "<=" (\a b -> truth (a <= b))
"#,
        ghc,
    );
}

#[test]
fn adr0173_i1_hashes_and_random_numbers_match_ghc() {
    assert_output(
        r#"module Main where

import Data.Bits
import Data.Char (ord)
import Data.Word
import Numeric (showHex)

hex :: Integral a => Int -> a -> String
hex n x = let s = showHex x "" in replicate (n - length s) '0' ++ s

fnv1a :: String -> Word64
fnv1a = go 14695981039346656037
  where
    go h [] = h
    go h (c:cs) = let h' = (h `xor` fromIntegral (ord c)) * 1099511628211 in h' `seq` go h' cs

-- SplitMix64 of peg-hs's WorkDir and of golem's test support.
splitMix :: (Word64, Word64) -> Word64 -> [Word64]
splitMix (m1, m2) s0 =
  let s = s0 + 0x9e3779b97f4a7c15
      z1 = (s `xor` shiftR s 30) * m1
      z2 = (z1 `xor` shiftR z1 27) * m2
  in (z2 `xor` shiftR z2 31) : splitMix (m1, m2) s

mix64 :: (Word64, Word64) -> Word64 -> [Word64]
mix64 (m1, m2) s0 =
  let s = s0 + 0x9e3779b97f4a7c15
      z1 = (s `xor` shiftR s 33) * m1
      z2 = (z1 `xor` shiftR z1 33) * m2
  in (z2 `xor` shiftR z2 33) : mix64 (m1, m2) s

-- The message with its padding, as big-endian 32-bit words in blocks of 16.
blocks :: String -> [[Word32]]
blocks msg = chunks 16 (toWords (bytes ++ [0x80] ++ replicate pad 0 ++ size))
  where
    bytes = map (fromIntegral . ord) msg :: [Word8]
    n = length bytes
    pad = (55 - n) `mod` 64
    size = [fromIntegral (shiftR (fromIntegral (8 * n) :: Word64) k) | k <- [56, 48 .. 0]]
    toWords (a:b:c:d:rest) =
      foldl (\acc x -> shiftL acc 8 .|. fromIntegral x) 0 [a, b, c, d] : toWords rest
    toWords _ = []

chunks :: Int -> [a] -> [[a]]
chunks _ [] = []
chunks k xs = take k xs : chunks k (drop k xs)

sha256 :: String -> String
sha256 msg = concatMap (hex 8) (foldl block h0 (blocks msg))
  where
    h0 = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]
    block hs ws = zipWith (+) hs (rounds hs (zip k256 (schedule ws)))
    schedule ws = take 64 (ws ++ go ws)
    go w16 =
      let [w0, w1, w9, w14] = map (w16 !!) [0, 1, 9, 14]
          s0 = rotateR w1 7 `xor` rotateR w1 18 `xor` shiftR w1 3
          s1 = rotateR w14 17 `xor` rotateR w14 19 `xor` shiftR w14 10
          w = w0 + s0 + w9 + s1
      in w : go (drop 1 w16 ++ [w])
    rounds hs [] = hs
    rounds hs ((k, w):more) = case hs of
      [a, b, c, d, e, f, g, h] ->
        let s1 = rotateR e 6 `xor` rotateR e 11 `xor` rotateR e 25
            ch = (e .&. f) `xor` (complement e .&. g)
            t1 = h + s1 + ch + k + w
            s0 = rotateR a 2 `xor` rotateR a 13 `xor` rotateR a 22
            maj = (a .&. b) `xor` (a .&. c) `xor` (b .&. c)
        in rounds [t1 + s0 + maj, a, b, c, d + t1, e, f, g] more
      _ -> hs

k256 :: [Word32]
k256 =
  [ 0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5
  , 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174
  , 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da
  , 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967
  , 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85
  , 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070
  , 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3
  , 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ]

sha1 :: String -> String
sha1 msg = concatMap (hex 8) (foldl block [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0] (blocks msg))
  where
    block hs ws = zipWith (+) hs (rounds 0 hs (take 80 (ws ++ go ws)))
    go w16 =
      let w = rotateL ((w16 !! 13) `xor` (w16 !! 8) `xor` (w16 !! 2) `xor` (w16 !! 0)) 1
      in w : go (drop 1 w16 ++ [w])
    rounds :: Int -> [Word32] -> [Word32] -> [Word32]
    rounds t hs (w:more) = case hs of
      [a, b, c, d, e] ->
        let (f, k)
              | t < 20 = ((b .&. c) .|. (complement b .&. d), 0x5a827999)
              | t < 40 = (b `xor` c `xor` d, 0x6ed9eba1)
              | t < 60 = ((b .&. c) .|. (b .&. d) .|. (c .&. d), 0x8f1bbcdc)
              | otherwise = (b `xor` c `xor` d, 0xca62c1d6)
        in rounds (t + 1) [rotateL a 5 + f + e + k + w, a, rotateL b 30, c, d] more
      _ -> hs
    rounds _ hs [] = hs

main :: IO ()
main = do
  mapM_ (putStrLn . hex 16 . fnv1a) ["", "a", "foobar"]
  mapM_ (putStrLn . hex 16) (take 4 (splitMix (0xbf58476d1ce4e5b9, 0x94d049bb133111eb) 0))
  mapM_ (putStrLn . hex 16) (take 4 (mix64 (0xff51afd7ed558ccd, 0xc4ceb9fe1a85ec53) 0))
  mapM_ (putStrLn . sha256) ["", "abc"]
  mapM_ (putStrLn . sha1) ["", "abc"]
"#,
        r#"cbf29ce484222325
af63dc4c8601ec8c
85944171f73967e8
e220a8397b1dcdaf
6e789e6aa1b965f4
06c45d188009454f
f88bb8a8724c81ec
9ca066f1a4ab2eea
d30b054265133dd7
d7f1515598b6b983
6ae4c48206c1097e
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
da39a3ee5e6b4b0d3255bfef95601890afd80709
a9993e364706816aba3e25717850c26c9cd0d89d
"#,
    );
}

#[test]
fn adr0173_i2_from_integral_between_integer_types() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word

-- Each value of one type converted to each of the ten types.
to :: Integral a => a -> String
to x =
  show (fromIntegral x :: Word8, fromIntegral x :: Word16, fromIntegral x :: Word32)
    ++ show (fromIntegral x :: Word64, fromIntegral x :: Word, fromIntegral x :: Int)
    ++ show (fromIntegral x :: Int8, fromIntegral x :: Int16)
    ++ show (fromIntegral x :: Int32, fromIntegral x :: Int64)

ends :: (Bounded a, Integral a) => a -> IO ()
ends z = mapM_ (putStrLn . to) [minBound, z, maxBound]

main :: IO ()
main = do
  ends (100 :: Word8)
  ends (0xfffe :: Word16)
  ends (0xfffffff0 :: Word32)
  ends (0x8000000000000001 :: Word64)
  ends (0xffffffff00000080 :: Word)
  ends (-2 :: Int8)
  ends (-200 :: Int16)
  ends (-70000 :: Int32)
  ends (-5000000000 :: Int64)
  ends (0x7fffffff80 :: Int)
  print (fromIntegral (0xfffe :: Word16) :: Int16)
  print (fromIntegral (fromIntegral (0xfffffff0 :: Word32) :: Int32) :: Int)
"#,
        r#"(0,0,0)(0,0,0)(0,0)(0,0)
(100,100,100)(100,100,100)(100,100)(100,100)
(255,255,255)(255,255,255)(-1,255)(255,255)
(0,0,0)(0,0,0)(0,0)(0,0)
(254,65534,65534)(65534,65534,65534)(-2,-2)(65534,65534)
(255,65535,65535)(65535,65535,65535)(-1,-1)(65535,65535)
(0,0,0)(0,0,0)(0,0)(0,0)
(240,65520,4294967280)(4294967280,4294967280,4294967280)(-16,-16)(-16,4294967280)
(255,65535,4294967295)(4294967295,4294967295,4294967295)(-1,-1)(-1,4294967295)
(0,0,0)(0,0,0)(0,0)(0,0)
(1,1,1)(9223372036854775809,9223372036854775809,-9223372036854775807)(1,1)(1,-9223372036854775807)
(255,65535,4294967295)(18446744073709551615,18446744073709551615,-1)(-1,-1)(-1,-1)
(0,0,0)(0,0,0)(0,0)(0,0)
(128,128,128)(18446744069414584448,18446744069414584448,-4294967168)(-128,128)(128,-4294967168)
(255,65535,4294967295)(18446744073709551615,18446744073709551615,-1)(-1,-1)(-1,-1)
(128,65408,4294967168)(18446744073709551488,18446744073709551488,-128)(-128,-128)(-128,-128)
(254,65534,4294967294)(18446744073709551614,18446744073709551614,-2)(-2,-2)(-2,-2)
(127,127,127)(127,127,127)(127,127)(127,127)
(0,32768,4294934528)(18446744073709518848,18446744073709518848,-32768)(0,-32768)(-32768,-32768)
(56,65336,4294967096)(18446744073709551416,18446744073709551416,-200)(56,-200)(-200,-200)
(255,32767,32767)(32767,32767,32767)(-1,32767)(32767,32767)
(0,0,2147483648)(18446744071562067968,18446744071562067968,-2147483648)(0,0)(-2147483648,-2147483648)
(144,61072,4294897296)(18446744073709481616,18446744073709481616,-70000)(-112,-4464)(-70000,-70000)
(255,65535,2147483647)(2147483647,2147483647,2147483647)(-1,-1)(2147483647,2147483647)
(0,0,0)(9223372036854775808,9223372036854775808,-9223372036854775808)(0,0)(0,-9223372036854775808)
(0,3584,3589934592)(18446744068709551616,18446744068709551616,-5000000000)(0,3584)(-705032704,-5000000000)
(255,65535,4294967295)(9223372036854775807,9223372036854775807,9223372036854775807)(-1,-1)(-1,9223372036854775807)
(0,0,0)(9223372036854775808,9223372036854775808,-9223372036854775808)(0,0)(0,-9223372036854775808)
(128,65408,4294967168)(549755813760,549755813760,549755813760)(-128,-128)(-128,549755813760)
(255,65535,4294967295)(9223372036854775807,9223372036854775807,9223372036854775807)(-1,-1)(-1,9223372036854775807)
-2
-16
"#,
    );
}

#[test]
fn adr0173_i2_double_conversions_round_once_and_wrap() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word

big :: Word64
big = 9223372036854775808

main :: IO ()
main = do
  print (fromIntegral (maxBound :: Word64) :: Double, realToFrac (maxBound :: Word64) :: Double)
  print (map fromIntegral [big, big + 1024, big + 1025, big + 3072, big + 3073, 255] :: [Double])
  print (fromIntegral (maxBound :: Word) :: Double, fromIntegral (maxBound :: Word8) :: Double)
  print (fromIntegral (minBound :: Int8) :: Double, fromIntegral (minBound :: Int64) :: Double)
  print (map fromIntegral [big, maxBound, big + 0x8000000000, big + 0x8000000001] :: [Float])
  print (round (300.0 :: Double) :: Word8, round (-1.0 :: Double) :: Word8, round (2.5 :: Double) :: Int64)
  print (round (1.0e19 :: Double) :: Word64, round (1.0e20 :: Double) :: Word64)
  print (round (1.0e19 :: Double) :: Int, round (0 / 0 :: Double) :: Int, round (1 / 0 :: Double) :: Int)
  print (round (-1.0e19 :: Double) :: Int, round (-1.0e300 :: Double) :: Int, round (-9.223372036854775808e18 :: Double) :: Int)
  print (round (9.223372036854774784e18 :: Double) :: Int, round (1.8446744073709552e19 :: Double) :: Word64)
  print (round (3.5 :: Float) :: Word16, round (-2.5 :: Float) :: Int8)
  print [18446744073709551616 :: Double, 14695981039346656037, 0xffffffffffffffffff, -9223372036854775808]
"#,
        r#"(1.8446744073709552e19,1.8446744073709552e19)
[9.223372036854776e18,9.223372036854776e18,9.223372036854778e18,9.22337203685478e18,9.22337203685478e18,255.0]
(1.8446744073709552e19,255.0)
(-128.0,-9.223372036854776e18)
[9.223372e18,1.8446744e19,9.223372e18,9.223373e18]
(44,255,2)
(10000000000000000000,7766279631452241920)
(-8446744073709551616,0,0)
(8446744073709551616,0,-9223372036854775808)
(9223372036854774784,0)
(4,-2)
[1.8446744073709552e19,1.4695981039346655e19,4.722366482869645e21,-9.223372036854776e18]
"#,
    );
}

#[test]
fn adr0173_i3_values_stay_normalized() {
    assert_output(
        r#"module Main where

import Data.Bits
import Data.Int
import Data.List (nub, sort)
import qualified Data.Map as Map
import Data.Word

-- A result that is not in the canonical form differs here from the same number made by
-- `fromIntegral`: in the comparison, as a key, when shown, when widened, or when divided.
canonical :: (Bits a, Integral a, Show a) => a -> Bool
canonical r =
  let same = fromIntegral (fromIntegral r :: Int) `asTypeOf` r
  in r == same
       && compare r same == EQ
       && Map.lookup same (Map.fromList [(r, 'x')]) == Just 'x'
       && show r == show same
       && toInteger r == toInteger same
       && r `quot` 3 == same `quot` 3
       && shiftR r 1 == shiftR same 1

results :: (Bounded a, FiniteBits a, Integral a) => [a]
results =
  concat
    [ [ a + b, a - b, a * b, negate a, abs a, signum a, complement a, a .&. b, a .|. b, xor a b
      , shiftL a 1, shiftL a 3, shiftR a 1, unsafeShiftL a 5, unsafeShiftR a 2, rotateL a 3, rotateR a 1
      , setBit a 7, clearBit a 7, complementBit a 7, bit 7, fromInteger 1000, fromIntegral (-1 :: Int)
      ]
    | a <- vs
    , b <- vs
    ]
    ++ [q | a <- vs, b <- [2, 3, 7], q <- [quot a b, rem a b, div a b, mod a b]]
  where
    vs = [minBound, minBound + 1, 0, 1, maxBound - 1, maxBound]

main :: IO ()
main = do
  print (all canonical (results :: [Word8]), all canonical (results :: [Word16]), all canonical (results :: [Word32]))
  print (all canonical (results :: [Word64]), all canonical (results :: [Word]))
  print (all canonical (results :: [Int8]), all canonical (results :: [Int16]), all canonical (results :: [Int32]))
  print (all canonical (results :: [Int64]))
  print (Map.lookup (1 :: Word8) (Map.fromList [(fromIntegral (257 :: Int), "found")]))
  print (sort [200 + 100, 5, maxBound :: Word8], nub [300 :: Word8, 44])
  print (sort [maxBound, 0, 1 :: Word64], maximum [1, maxBound :: Word64])
"#,
        r#"(True,True,True)
(True,True)
(True,True,True)
True
Just "found"
([5,44,255],[44])
([0,1,18446744073709551615],18446744073709551615)
"#,
    );
}

#[test]
fn adr0173_i4_show_read_and_show_hex() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word
import Numeric (showHex)

main :: IO ()
main = do
  print [maxBound, 9223372036854775808 :: Word64] >> print (maxBound :: Word, minBound :: Int64)
  putStrLn (showsPrec 7 (-5 :: Int8) "" ++ showsPrec 6 (-5 :: Int8) "" ++ showsPrec 7 (5 :: Word8) "")
  print (Just (-5 :: Int32), [200 :: Word8, 7], Just (maxBound :: Word64))
  print (read "300" :: Int8, read "-1" :: Word8, read "18446744073709551615" :: Word64)
  print (read "0xff" :: Word8, map read ["0o17", "0b101", "0XfF"] :: [Int], read "0B11" :: Int16)
  print (read " ( 5 ) " :: Word8, map read ["(-5)", "- 5"] :: [Int], read "((( - 7 )))" :: Int64)
  print (read "18446744073709551616" :: Word8, read "36893488147419103233" :: Word64)
  print (reads "12abc" :: [(Word8, String)], reads "0xg" :: [(Int, String)], reads "0b2" :: [(Word, String)])
  print [reads "12.5" :: [(Int, String)], reads "1e3", reads "-(5)", reads "1e-3", reads "(5", reads "", reads "x"]
  print [reads "12." :: [(Int, String)], reads "1e", reads "1e+", reads "0o8", reads "007 8", reads "(1) 2", reads "--5"]
  print (read "[1, 2,300]" :: [Word8])
  putStrLn (showHex (255 :: Word8) (showHex (maxBound :: Word64) (' ' : showHex (0 :: Int) (showHex (127 :: Int8) ""))))
"#,
        r#"[18446744073709551615,9223372036854775808]
(18446744073709551615,-9223372036854775808)
(-5)-55
(Just (-5),[200,7],Just 18446744073709551615)
(44,255,18446744073709551615)
(255,[15,5,255],3)
(5,[-5,-5],-7)
(0,1)
([(12,"abc")],[(0,"xg")],[(0,"b2")])
[[],[],[],[],[],[],[]]
[[(12,".")],[(1,"e")],[(1,"e+")],[(0,"o8")],[(7," 8")],[(1," 2")],[]]
[1,2,44]
ffffffffffffffffff 07f
"#,
    );
}

#[test]
fn adr0173_i5_literals_and_patterns_wrap() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word
import Numeric (showHex)

name :: Word8 -> String
name n = case n of
  44 -> "a"
  _ -> "b"

minusOne :: Word8 -> Int
minusOne (-1) = 1
minusOne _ = 0

wraps :: Word8 -> Int
wraps 300 = 1
wraps _ = 0

least :: Int -> Int
least (-9223372036854775808) = 1
least _ = 0

large :: Word64 -> Int
large 14695981039346656037 = 1
large 0xffffffffffffffff = 2
large _ = 0

negative :: Int8 -> Int
negative 0xff = 1
negative (-128) = 2
negative _ = 0

main :: IO ()
main = do
  putStrLn (showHex (14695981039346656037 :: Word64) "")
  print (-9223372036854775808 :: Int, 9223372036854775808 :: Int64, 18446744073709551615 :: Word)
  print (0xff :: Int8, [300, 0o777 :: Word8], -1 :: Word16) >> print (65536 :: Int16)
  print (name (300 :: Word8), map minusOne [255, 1], wraps 44)
  print (map least [minBound, 0], map large [14695981039346656037, maxBound, 1])
  print (map negative [-1, minBound, 1])
  print (0xffffffffffffffff :: Int, 0xffffffffffffffff :: Word64, [-(5 :: Int8), -128])
  print (9223372036854775808 :: Double, -9223372036854775808 :: Double, 0xffffffffffffffff :: Double)
"#,
        r#"cbf29ce484222325
(-9223372036854775808,-9223372036854775808,18446744073709551615)
(-1,[44,255],65535)
0
("a",[1,0],1)
([1,0],[1,2,0])
[1,2,0]
(-1,18446744073709551615,[-5,-128])
(9.223372036854776e18,-9.223372036854776e18,1.8446744073709552e19)
"#,
    );
}

#[test]
fn adr0173_i5_large_decimal_int_literals_are_rejected() {
    for decls in [
        "x :: Int\nx = 9223372036854775808",
        "x :: Integer\nx = 9223372036854775808",
        "x :: Int\nx = -9223372036854775809",
        "x :: Int\nx = -(9223372036854775808)",
        "x :: Num a => a\nx = 14695981039346656037",
        "x :: Num a => a\nx = -9223372036854775808",
        "x :: Word64\nx = 18446744073709551616",
        "x :: Word8\nx = 0x10000000000000000",
        "x :: Int -> Int\nx 9223372036854775808 = 1\nx _ = 0",
        "newtype N = N Int\ninstance Num N where\n  fromInteger = N\nx :: N\nx = 9223372036854775808",
    ] {
        let e = compile_error(decls);
        assert!(e.contains("bad integer literal"), "{decls}: {e}");
    }
}

#[test]
fn adr0173_i6_division_failures_throw() {
    assert_output(
        r#"module Main where

import Control.Exception
import Data.Int
import Data.Word

err :: a -> IO ()
err x = catch (evaluate x >> putStrLn "a value") (\(ErrorCall m) -> putStrLn m)

-- The divisor is not a constant for the compiler.
zero :: Num a => String -> a
zero s = fromIntegral (length s)

fails :: (Bounded a, Integral a) => a -> a -> IO ()
fails a z = mapM_ err [quot a z, rem a z, div a z, mod a z] >> err (quotRem a z) >> err (divMod a z)

main :: IO ()
main = do
  err (div (1 :: Word8) 0)
  err (mod (1 :: Int) 0)
  err (div (minBound :: Int8) (-1))
  err (quot (minBound :: Int64) (-1))
  err (div (minBound :: Int) (-1))
  print (rem (minBound :: Int8) (-1), [mod (minBound :: Int) (-1), quot 7 (-1)], div (-7 :: Int16) (-1))
  fails (1 :: Word64) (zero "")
  fails (1 :: Int32) (zero "")
  fails (1 :: Int) (zero "")
  let m = negate (zero "x") :: Int
      n = negate (zero "x") :: Int8
  err (quot minBound m)
  err (div minBound n)
  print (rem minBound m, mod minBound n) >> print (snd (quotRem minBound m), snd (divMod minBound n))
  err (fst (quotRem minBound m))
  err (fst (divMod minBound n))
  print (div (maxBound :: Word64) (negate (zero "x")), quot (maxBound :: Word8) (negate (zero "x")))
  r <- try (evaluate (1 `div` (zero "" :: Int)))
  putStrLn (either (\e -> const "caught" (e :: SomeException)) show r)
  print [[a `div` b, a `mod` b, a `quot` b, a `rem` b] | a <- [-7, 7, 6, -6, 0], b <- [2, -2, 3, -3 :: Int]]
  print [[a `div` 2, a `mod` 2, a `div` (-2), a `mod` (-2), a `div` 7, a `mod` 7] | a <- [-7, 7, 6, -6, 0, minBound, maxBound :: Int]]
"#,
        r#"divide by zero
divide by zero
arithmetic overflow
arithmetic overflow
arithmetic overflow
(0,[0,-7],7)
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
divide by zero
arithmetic overflow
arithmetic overflow
(0,0)
(0,0)
arithmetic overflow
arithmetic overflow
(1,1)
caught
[[-4,1,-3,-1],[3,-1,3,-1],[-3,2,-2,-1],[2,-1,2,-1],[3,1,3,1],[-4,-1,-3,1],[2,1,2,1],[-3,-2,-2,1],[3,0,3,0],[-3,0,-3,0],[2,0,2,0],[-2,0,-2,0],[-3,0,-3,0],[3,0,3,0],[-2,0,-2,0],[2,0,2,0],[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0]]
[[-4,1,3,-1,-1,0],[3,1,-4,-1,1,0],[3,0,-3,0,0,6],[-3,0,3,0,-1,1],[0,0,0,0,0,0],[-4611686018427387904,0,4611686018427387904,0,-1317624576693539402,6],[4611686018427387903,1,-4611686018427387904,-1,1317624576693539401,0]]
"#,
    );
}

#[test]
fn adr0173_i7_enumerations_stop_at_bounds() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word

data Color = Red | Green | Blue deriving (Eq, Show, Enum)

near :: (Bounded a, Enum a, Num a) => [[a]]
near =
  [ [maxBound - 2 ..], [maxBound ..], [minBound .. minBound + 2], [maxBound - 1 .. maxBound]
  , [maxBound - 5, maxBound - 3 ..], [minBound + 5, minBound + 3 ..], [minBound + 1, minBound ..]
  , [maxBound, maxBound - 2 .. maxBound - 5], [5, 4 .. 6], [5, 6 .. 4], [5, 7 .. 5], [5, 3 .. 5], [7 .. 6]
  , [minBound, maxBound ..], [maxBound, minBound ..], take 3 [4, 4 ..], take 2 [4, 4 .. 4]
  ]

main :: IO ()
main = do
  print ([250 ..] :: [Word8], [250, 252 .. 255] :: [Word8])
  print ([1, 50 ..] :: [Int8], [3, 2 ..] :: [Word8])
  print (take 2 [maxBound :: Int ..], last ([1, 3 ..] :: [Word8]), length [minBound .. maxBound :: Int16])
  print (near :: [[Word8]])
  print (near :: [[Word16]])
  print (near :: [[Word32]])
  print (near :: [[Word64]])
  print (near :: [[Word]])
  print (near :: [[Int8]])
  print (near :: [[Int16]])
  print (near :: [[Int32]])
  print (near :: [[Int64]])
  print (near :: [[Int]])
  print ([Red .. Blue], [Red, Blue .. Blue], [False .. True]) >> print (['a' .. 'e'], ['a', 'c' .. 'i'])
  print (sum [x * x | x <- [1 .. 10 :: Int]], [10, 8 .. 1 :: Int], [9223372036854775806 .. 9223372036854775807 :: Word64])
"#,
        r#"([250,251,252,253,254,255],[250,252,254])
([1,50,99],[3,2,1,0])
([9223372036854775807],255,65536)
[[253,254,255],[255],[0,1,2],[254,255],[250,252,254],[5,3,1],[1,0],[255,253,251],[],[],[5],[5],[],[0,255],[255,0],[4,4,4],[4,4]]
[[65533,65534,65535],[65535],[0,1,2],[65534,65535],[65530,65532,65534],[5,3,1],[1,0],[65535,65533,65531],[],[],[5],[5],[],[0,65535],[65535,0],[4,4,4],[4,4]]
[[4294967293,4294967294,4294967295],[4294967295],[0,1,2],[4294967294,4294967295],[4294967290,4294967292,4294967294],[5,3,1],[1,0],[4294967295,4294967293,4294967291],[],[],[5],[5],[],[0,4294967295],[4294967295,0],[4,4,4],[4,4]]
[[18446744073709551613,18446744073709551614,18446744073709551615],[18446744073709551615],[0,1,2],[18446744073709551614,18446744073709551615],[18446744073709551610,18446744073709551612,18446744073709551614],[5,3,1],[1,0],[18446744073709551615,18446744073709551613,18446744073709551611],[],[],[5],[5],[],[0,18446744073709551615],[18446744073709551615,0],[4,4,4],[4,4]]
[[18446744073709551613,18446744073709551614,18446744073709551615],[18446744073709551615],[0,1,2],[18446744073709551614,18446744073709551615],[18446744073709551610,18446744073709551612,18446744073709551614],[5,3,1],[1,0],[18446744073709551615,18446744073709551613,18446744073709551611],[],[],[5],[5],[],[0,18446744073709551615],[18446744073709551615,0],[4,4,4],[4,4]]
[[125,126,127],[127],[-128,-127,-126],[126,127],[122,124,126],[-123,-125,-127],[-127,-128],[127,125,123],[],[],[5],[5],[],[-128,127],[127,-128],[4,4,4],[4,4]]
[[32765,32766,32767],[32767],[-32768,-32767,-32766],[32766,32767],[32762,32764,32766],[-32763,-32765,-32767],[-32767,-32768],[32767,32765,32763],[],[],[5],[5],[],[-32768,32767],[32767,-32768],[4,4,4],[4,4]]
[[2147483645,2147483646,2147483647],[2147483647],[-2147483648,-2147483647,-2147483646],[2147483646,2147483647],[2147483642,2147483644,2147483646],[-2147483643,-2147483645,-2147483647],[-2147483647,-2147483648],[2147483647,2147483645,2147483643],[],[],[5],[5],[],[-2147483648,2147483647],[2147483647,-2147483648],[4,4,4],[4,4]]
[[9223372036854775805,9223372036854775806,9223372036854775807],[9223372036854775807],[-9223372036854775808,-9223372036854775807,-9223372036854775806],[9223372036854775806,9223372036854775807],[9223372036854775802,9223372036854775804,9223372036854775806],[-9223372036854775803,-9223372036854775805,-9223372036854775807],[-9223372036854775807,-9223372036854775808],[9223372036854775807,9223372036854775805,9223372036854775803],[],[],[5],[5],[],[-9223372036854775808,9223372036854775807],[9223372036854775807,-9223372036854775808],[4,4,4],[4,4]]
[[9223372036854775805,9223372036854775806,9223372036854775807],[9223372036854775807],[-9223372036854775808,-9223372036854775807,-9223372036854775806],[9223372036854775806,9223372036854775807],[9223372036854775802,9223372036854775804,9223372036854775806],[-9223372036854775803,-9223372036854775805,-9223372036854775807],[-9223372036854775807,-9223372036854775808],[9223372036854775807,9223372036854775805,9223372036854775803],[],[],[5],[5],[],[-9223372036854775808,9223372036854775807],[9223372036854775807,-9223372036854775808],[4,4,4],[4,4]]
([Red,Green,Blue],[Red,Blue],[False,True])
("abcde","acegi")
(385,[10,8,6,4,2],[9223372036854775806,9223372036854775807])
"#,
    );
}

#[test]
fn adr0173_i7_enum_errors_and_ix_match_ghc() {
    assert_output(
        r#"module Main where

import Control.Exception
import Data.Int
import Data.Ix
import Data.Word

err :: a -> IO ()
err x = catch (evaluate x >> putStrLn "a value") (\(ErrorCall m) -> putStrLn m)

ends :: (Bounded a, Enum a) => a -> IO ()
ends z = err (succ (maxBound `asTypeOf` z)) >> err (pred (minBound `asTypeOf` z))

main :: IO ()
main = do
  ends (0 :: Word8) >> ends (0 :: Word16) >> ends (0 :: Word32) >> ends (0 :: Word64) >> ends (0 :: Word)
  ends (0 :: Int8) >> ends (0 :: Int16) >> ends (0 :: Int32) >> ends (0 :: Int64) >> ends (0 :: Int)
  err (toEnum 300 :: Word8)
  err (toEnum (-1) :: Word16)
  err (toEnum 4294967296 :: Word32)
  err (toEnum (-1) :: Word64)
  err (toEnum (-1) :: Word)
  err (toEnum 128 :: Int8)
  err (toEnum (-32769) :: Int16)
  err (toEnum 2147483648 :: Int32)
  err (fromEnum (maxBound :: Word64))
  err (fromEnum (9223372036854775808 :: Word))
  print ([succ 1, toEnum 255 :: Word8], pred (1 :: Int8)) >> print (fromEnum (200 :: Word8), toEnum (-5) :: Int64)
  print (index (minBound :: Int8, maxBound) 100, rangeSize (minBound :: Int8, maxBound))
  print (index (9223372036854775808 :: Word64, maxBound) 9223372036854775813, range (250, 255 :: Word8))
  print (index (-5, 5 :: Int64) 0, rangeSize (5, 4 :: Word)) >> print (inRange (3, 9 :: Word16) 9, inRange (3, 9 :: Word32) 2)
  print (index ((0, 0), (3, 3 :: Int16)) (2 :: Word8, 1), range ((1, 2), (2, 3 :: Int32)) :: [(Word8, Int32)])
"#,
        r#"Enum.succ{Word8}: tried to take `succ' of last tag in enumeration
Enum.pred{Word8}: tried to take `pred' of first tag in enumeration
Enum.succ{Word16}: tried to take `succ' of last tag in enumeration
Enum.pred{Word16}: tried to take `pred' of first tag in enumeration
Enum.succ{Word32}: tried to take `succ' of last tag in enumeration
Enum.pred{Word32}: tried to take `pred' of first tag in enumeration
Enum.succ{Word64}: tried to take `succ' of last tag in enumeration
Enum.pred{Word64}: tried to take `pred' of first tag in enumeration
Enum.succ{Word}: tried to take `succ' of last tag in enumeration
Enum.pred{Word}: tried to take `pred' of first tag in enumeration
Enum.succ{Int8}: tried to take `succ' of last tag in enumeration
Enum.pred{Int8}: tried to take `pred' of first tag in enumeration
Enum.succ{Int16}: tried to take `succ' of last tag in enumeration
Enum.pred{Int16}: tried to take `pred' of first tag in enumeration
Enum.succ{Int32}: tried to take `succ' of last tag in enumeration
Enum.pred{Int32}: tried to take `pred' of first tag in enumeration
Enum.succ{Int64}: tried to take `succ' of last tag in enumeration
Enum.pred{Int64}: tried to take `pred' of first tag in enumeration
Enum.succ{Int}: tried to take `succ' of last tag in enumeration
Enum.pred{Int}: tried to take `pred' of first tag in enumeration
Enum.toEnum{Word8}: tag (300) is outside of enumeration's range (0,255)
Enum.toEnum{Word16}: tag (-1) is outside of enumeration's range (0,65535)
Enum.toEnum{Word32}: tag (4294967296) is outside of enumeration's range (0,4294967295)
Enum.toEnum{Word64}: tag (-1) is outside of enumeration's range (0,18446744073709551615)
Enum.toEnum{Word}: tag (-1) is outside of enumeration's range (0,18446744073709551615)
Enum.toEnum{Int8}: tag (128) is outside of enumeration's range (-128,127)
Enum.toEnum{Int16}: tag (-32769) is outside of enumeration's range (-32768,32767)
Enum.toEnum{Int32}: tag (2147483648) is outside of enumeration's range (-2147483648,2147483647)
Enum.fromEnum{Word64}: value (18446744073709551615) is outside of Int's bounds (-9223372036854775808,9223372036854775807)
Enum.fromEnum{Word}: value (9223372036854775808) is outside of Int's bounds (-9223372036854775808,9223372036854775807)
([2,255],0)
(200,-5)
(228,256)
(5,[250,251,252,253,254,255])
(5,0)
(True,False)
(9,[(1,2),(1,3),(2,2),(2,3)])
"#,
    );
}

#[test]
fn adr0173_i8_types_are_distinct() {
    assert_output(
        r#"{-# LANGUAGE MagicHash #-}
module Main where

import Data.Int
import Data.Word
import GHC.Exts (Int (..), Word (..), int2Word#)

class C a where
  name :: a -> String

instance C Word8 where name _ = "Word8"
instance C Word16 where name _ = "Word16"
instance C Word32 where name _ = "Word32"
instance C Word64 where name _ = "Word64"
instance C Word where name _ = "Word"
instance C Int8 where name _ = "Int8"
instance C Int16 where name _ = "Int16"
instance C Int32 where name _ = "Int32"
instance C Int64 where name _ = "Int64"
instance C Int where name _ = "Int"

toWord :: Int -> Word
toWord (I# i) = W# (int2Word# i)

main :: IO ()
main = do
  putStrLn (unwords [name (0 :: Word8), name (0 :: Word16), name (0 :: Word32), name (0 :: Word64), name (0 :: Word)])
  putStrLn (unwords [name (0 :: Int8), name (0 :: Int16), name (0 :: Int32), name (0 :: Int64), name (0 :: Int)])
  print (toWord (-1))
"#,
        "Word8 Word16 Word32 Word64 Word\nInt8 Int16 Int32 Int64 Int\n18446744073709551615\n",
    );
    let types = [
        "Word8", "Word16", "Word32", "Word64", "Word", "Int8", "Int16", "Int32", "Int64", "Int",
    ];
    for (i, a) in types.iter().enumerate() {
        let b = types[(i + 1) % types.len()];
        compile_error(&format!("f :: {a} -> {b}\nf x = x"));
    }
    compile_error("f :: Int -> Word8\nf x = x");
    compile_error("f :: Word64 -> Word -> Word64\nf x y = x + y");
}

#[test]
fn adr0173_i9_storable_uses_type_width() {
    assert_output(
        r#"module Main where

import Data.Int
import Data.Word
import Foreign.Marshal.Alloc (allocaBytes)
import Foreign.Ptr (Ptr, castPtr, plusPtr)
import Foreign.Storable

bytes :: Ptr Word8 -> IO [Word8]
bytes p = mapM (\i -> peek (plusPtr p i)) [0 .. 15]

-- `x` between bytes that must not change, and the value that is read back.
check :: (Eq a, Show a, Storable a) => a -> IO ()
check x =
  allocaBytes 16 $ \p -> do
    mapM_ (\i -> poke (plusPtr p i) (0xaa :: Word8)) [0 .. 15]
    poke (castPtr (plusPtr p 4)) x
    bs <- bytes p
    y <- peek (castPtr (plusPtr p 4))
    pokeByteOff p 0 x
    z <- peekByteOff p 0
    print (sizeOf x, alignment x, bs)
    print (y, x == y, x == z)

main :: IO ()
main = do
  check (0x80 :: Word8)
  check (0x8001 :: Word16)
  check (0x80010203 :: Word32)
  check (0x8001020304050607 :: Word64)
  check (maxBound :: Word)
  check (-2 :: Int8)
  check (-2 :: Int16)
  check (-300 :: Int32)
  check (minBound :: Int64)
  check (-3 :: Int)
"#,
        r#"(1,1,[170,170,170,170,128,170,170,170,170,170,170,170,170,170,170,170])
(128,True,True)
(2,2,[170,170,170,170,1,128,170,170,170,170,170,170,170,170,170,170])
(32769,True,True)
(4,4,[170,170,170,170,3,2,1,128,170,170,170,170,170,170,170,170])
(2147549699,True,True)
(8,8,[170,170,170,170,7,6,5,4,3,2,1,128,170,170,170,170])
(9223655723807081991,True,True)
(8,8,[170,170,170,170,255,255,255,255,255,255,255,255,170,170,170,170])
(18446744073709551615,True,True)
(1,1,[170,170,170,170,254,170,170,170,170,170,170,170,170,170,170,170])
(-2,True,True)
(2,2,[170,170,170,170,254,255,170,170,170,170,170,170,170,170,170,170])
(-2,True,True)
(4,4,[170,170,170,170,212,254,255,255,170,170,170,170,170,170,170,170])
(-300,True,True)
(8,8,[170,170,170,170,0,0,0,0,0,0,0,128,170,170,170,170])
(-9223372036854775808,True,True)
(8,8,[170,170,170,170,253,255,255,255,255,255,255,255,170,170,170,170])
(-3,True,True)
"#,
    );
}

#[test]
fn adr0173_i10_interface_names_types() {
    let src = "module M (f, g) where\nimport Data.Int\nimport Data.Word\n\
        f :: Word8 -> Word -> Int32\nf _ _ = 0\n\
        g :: Word16 -> Word32 -> Word64 -> Int8 -> Int16 -> Int64 -> Int\ng _ _ _ _ _ _ = 0\n";
    let out = compile_program_with_options(
        &[SourceText::utf8("M.hs", src)],
        &HaskellCompileOptions::default(),
    )
    .expect("compile");
    for (name, types) in [
        (
            "f",
            &["GHC.Word.Word8", "Prelude.Word", "GHC.Int.Int32"][..],
        ),
        (
            "g",
            &[
                "GHC.Word.Word16",
                "GHC.Word.Word32",
                "GHC.Word.Word64",
                "GHC.Int.Int8",
                "GHC.Int.Int16",
                "GHC.Int.Int64",
                "Prelude.Int",
            ],
        ),
    ] {
        let export = out.interface.exports.iter().find(|e| e.name == name);
        let scheme = format!("{:?}", export.expect("export").scheme);
        let found: Vec<&str> = scheme
            .split('"')
            .filter(|s| s.starts_with("GHC.") || s.starts_with("Prelude."))
            .collect();
        assert_eq!(found, types, "{scheme}");
    }
}

#[test]
fn adr0173_i11_int_programs_are_unchanged() {
    assert_output(
        r#"module Main where

import Data.Bits
import qualified Data.ByteString as BS
import qualified Data.ByteString.Char8 as BC
import qualified Data.Text as T
import qualified Data.Text.Encoding as TE
import Data.List (foldl')

collatz :: Int -> Int
collatz n = go n 0
  where
    go 1 acc = acc
    go k acc = go (if even k then k `div` 2 else 3 * k + 1) (acc + 1)

main :: IO ()
main = do
  print (foldl' (\h x -> (h `xor` x) * 16777619 .&. 0xffffffff) 2166136261 [1 .. 1000 :: Int])
  print (maximum (map collatz [1 .. 300]), gcd (84 :: Int) 36, 2 ^ (20 :: Int) :: Int)
  print (map (`divMod` 7) [-15, 15 :: Int], map (`quotRem` (-7)) [-15, 15 :: Int])
  print ([shiftR (-256) 4, shiftL 3 70, complement 5 :: Int], testBit (5 :: Int) 2, popCount (255 :: Int))
  print (map (rotateL (1 :: Int)) [0, 65], map (rotateR (1 :: Int)) [1, 63], finiteBitSize (0 :: Int))
  print (BS.unpack (BC.pack "abc\255"), BC.unpack (BS.pack [104, 105]), BS.pack [1, 2] < BS.pack [1, 3])
  print (T.length (T.pack "h\233llo"), BS.length (TE.encodeUtf8 (T.pack "h\233llo")), T.toUpper (T.pack "abc"))
  print (round (2.5 :: Double) :: Int, round (-3.5 :: Double) :: Int, fromIntegral (7 :: Int) / 2 :: Double)
  print (map read ["42", "-42"] :: [Int], reads "17 rest" :: [(Int, String)], show (minBound :: Int))
  print [[1 .. 5], [1, 3 .. 9], take 3 [7 ..], [5, 4 .. 1 :: Int]]
  print (sin 1 :: Double, sqrt 2 :: Double)
"#,
        r#"898605293
(127,12,1048576)
([(-3,6),(2,1)],[(2,-1),(-2,1)])
([-16,0,-6],True,8)
([1,2],[-9223372036854775808,2],64)
([97,98,99,255],"hi",True)
(5,6,"ABC")
(2,-4,3.5)
([42,-42],[(17," rest")],"-9223372036854775808")
[[1,2,3,4,5],[1,3,5,7,9],[7,8,9],[5,4,3,2,1]]
(0.8414709848078965,1.4142135623730951)
"#,
    );
}
