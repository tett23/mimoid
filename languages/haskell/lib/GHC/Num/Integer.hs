-- The logarithm of exact integers (ADR 0175).
module GHC.Num.Integer
  ( Integer
  , integerLog2
  ) where

import Prelude

prim'integerBits :: Integer -> Int

-- The floor of the logarithm to the base 2, and 0 for a number below 1.
integerLog2 :: Integer -> Word
integerLog2 n = if n < 1 then 0 else fromIntegral (prim'integerBits n - 1)
