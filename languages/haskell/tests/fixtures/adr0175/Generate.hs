-- Writes the table of ADR 0175 (A2) with the results of GHC. From `languages/haskell`:
--
--   runghc tests/fixtures/adr0175/Generate.hs > tests/fixtures/adr0175/results.txt
--
-- A line has the numbers a and b in hexadecimal, the amount k of the shift in decimal, and
-- the results of the operations of `results` in hexadecimal, or `_` where the result is not
-- below 2^4096. Up to 256 bits, `show a` and `show b` follow. The last two lines have only
-- the `show` of the longest numbers. An empty line parts the short numbers from the long ones.
module Main where

import Data.Bits
import Data.List (unfoldr)
import Data.Word (Word64)
import Numeric (showHex)

-- SplitMix64.
randoms :: Word64 -> [Word64]
randoms = unfoldr (\s -> let s' = s + 0x9E3779B97F4A7C15 in Just (mix s', s'))
  where
    mix z0 =
      let z1 = (z0 `xor` shiftR z0 30) * 0xBF58476D1CE4E5B9
          z2 = (z1 `xor` shiftR z1 27) * 0x94D049BB133111EB
      in z2 `xor` shiftR z2 31

-- A number of exactly the given bits, with either sign.
number :: Int -> [Word64] -> (Integer, [Word64])
number bits (s : rs)
  | bits == 0 = (0, rs)
  | otherwise = (if odd s then negate magnitude else magnitude, rest)
  where
    (ws, rest) = splitAt ((bits + 63) `div` 64) rs
    joined = foldl (\acc w -> shiftL acc 64 .|. toInteger w) 0 ws
    magnitude = setBit (joined .&. (bit (bits - 1) - 1)) (bits - 1)
number _ [] = error "no more random numbers"

data Pair = Pair Integer Integer Int Bool

pairs :: Int -> Int -> Int -> [Word64] -> [Pair]
pairs 0 _ _ _ = []
pairs count low high (r1 : r2 : r3 : rs) = Pair a b k (high <= 256) : pairs (count - 1) low high rest
  where
    bits r = low + fromIntegral (r `mod` fromIntegral (high - low + 1))
    (a, rs') = number (bits r1) rs
    (b0, rest) = number (bits r2) rs'
    b = if b0 == 0 then 1 else b0
    k = fromIntegral (r3 `mod` fromIntegral (high + 1))
pairs _ _ _ _ = error "no more random numbers"

results :: Integer -> Integer -> Int -> [Integer]
results a b k =
  [a + b, a - b, a * b, quot a b, rem a b, div a b, mod a b, gcd a b, a .&. b, xor a b, shiftR a k]

hex :: Integer -> String
hex n
  | abs n >= 2 ^ (4096 :: Int) = "_"
  | n < 0 = '-' : showHex (negate n) ""
  | otherwise = showHex n ""

line :: Pair -> String
line (Pair a b k short) =
  unwords ([hex a, hex b, show k] ++ map hex (results a b k) ++ (if short then [show a, show b] else []))

main :: IO ()
main = do
  mapM_ (putStrLn . line) (pairs 400 0 256 (randoms 175))
  putStrLn ""
  mapM_ (putStrLn . line) (pairs 8 257 4095 (randoms 4095))
  let longest = fst (number 4095 (randoms 1))
  mapM_ (putStrLn . shown) [abs longest, negate (abs longest)]
  where
    shown a = unwords ([hex a, "1", "0"] ++ replicate 11 "_" ++ [show a, "1"])
