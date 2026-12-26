{-# LANGUAGE UnboxedTuples #-}
-- GHC.Num, which the output of happy imports (ADR 0204). It has none of the functions that GHC
-- makes `Integer` of, except `quotRemInteger`.
module GHC.Num
  ( Num (..)
  , subtract
  , quotRemInteger
  , Integer
  , Natural
  ) where

import Numeric.Natural (Natural)

quotRemInteger :: Integer -> Integer -> (# Integer, Integer #)
quotRemInteger a b = case quotRem a b of
  (q, r) -> (# q, r #)
