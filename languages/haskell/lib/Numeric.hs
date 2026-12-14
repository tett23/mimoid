-- Showing numbers (ADR 0049).
module Numeric (showHex) where

-- The hexadecimal digits of a non-negative number, in lower case, as GHC's showHex.
showHex :: Integral a => a -> ShowS
showHex x s =
  let n = toInteger x
  in if n < 0 then error "Numeric.showHex: can't show negative numbers" else hexDigits n s

hexDigits :: Int -> String -> String
hexDigits n acc =
  let q = n `quot` 16
      d = n `rem` 16
      c = if d < 10 then prim'chr (48 + d) else prim'chr (87 + d)
  in if q == 0 then c : acc else hexDigits q (c : acc)
