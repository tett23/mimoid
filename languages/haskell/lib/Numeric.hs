-- Showing and reading numbers (ADR 0049).
module Numeric (Floating (..), intToDigit, readHex, showHex) where

import Data.Char (digitToInt, intToDigit, isHexDigit)

-- The hexadecimal digits of a non-negative number, in lower case, as GHC's showHex.
showHex :: Integral a => a -> ShowS
showHex x s =
  if x < 0 then error "Numeric.showHex: can't show negative numbers" else hexDigits x s

readHex :: (Eq a, Num a) => String -> [(a, String)]
readHex s =
  case span isHexDigit s of
    ([], _) -> []
    (ds, rest) -> [(foldl' (\acc c -> acc * 16 + fromIntegral (digitToInt c)) 0 ds, rest)]

-- The digits are taken in the type of the number, which may hold more than an Int.
hexDigits :: Integral a => a -> String -> String
hexDigits x acc =
  let q = x `quot` 16
      d = fromIntegral (x `rem` 16)
      c = if d < 10 then prim'chr (48 + d) else prim'chr (87 + d)
  in if q == 0 then c : acc else hexDigits q (c : acc)
