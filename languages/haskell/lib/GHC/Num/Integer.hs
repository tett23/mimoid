-- The logarithm of exact integers (ADR 0175).
module GHC.Num.Integer
  ( Integer
  , integerLog2
  ) where

import Prelude

-- The floor of the logarithm to the base 2, and 0 for a number below 1.
integerLog2 :: Integer -> Word
integerLog2 n
  | n < 1 = 0
  | n < 18446744073709551616 = search 32 0 1
  | otherwise = search 2048 0 1
  where
    -- p is 2^k and at most n. The exponents e halve down to 1. Their sum is at most 4095, so
    -- no power reaches the limit of the exact integers.
    search :: Int -> Int -> Integer -> Word
    search !e !k !p
      | e == 0 = fromIntegral k
      | q <= n = search (e `quot` 2) (k + e) q
      | otherwise = search (e `quot` 2) k p
      where q = p * 2 ^ e
