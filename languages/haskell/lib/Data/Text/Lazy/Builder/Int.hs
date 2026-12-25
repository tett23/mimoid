-- Integers in builders of lazy text (ADR 0198), as in text 2.1.3.
module Data.Text.Lazy.Builder.Int (decimal, hexadecimal) where

import Data.Text.Lazy.Builder

decimal :: Integral a => a -> Builder
decimal i = number (show (toInteger i))

hexadecimal :: Integral a => a -> Builder
hexadecimal i
  | i < 0 = error "Data.Text.Lazy.Builder.Int.hexadecimal: applied to negative number"
  | otherwise = go i mempty
  where
    go n rest
      | n < 16 = digit (fromIntegral n) <> rest
      | otherwise = go (n `quot` 16) (digit (fromIntegral (n `rem` 16)) <> rest)
    digit n = singleton (prim'chr (if n < 10 then 48 + n else 87 + n))
