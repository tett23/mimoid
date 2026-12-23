{-# LANGUAGE OverloadedStrings #-}
module Main where

import Data.Bits
import qualified Data.Text as T
import Numeric (readHex)

-- A `Text` literal, because a `String` literal of this length does not compile.
table :: T.Text
table = "@ROWS@"

rows :: [String]
rows = lines (T.unpack table)

hex :: String -> Integer
hex ('-':ds) = negate (hex ds)
hex ds = fst (head (readHex ds))

-- The operations of the row whose results are not those of GHC.
wrong :: [String] -> [String]
wrong (a':b':k':fields) =
  [op | (op, r, field) <- zip3 ops (results (hex a') (hex b') (read k')) fields, field /= "_", r /= hex field]
    ++ [shown | (x, shown) <- zip [hex a', hex b'] (drop 11 fields), show x /= shown]
wrong _ = ["row"]

ops :: [String]
ops = words "+ - * quot rem div mod gcd .&. xor shiftR"

results :: Integer -> Integer -> Int -> [Integer]
results a b k = [a + b, a - b, a * b, q, r, d, m, gcd a b, a .&. b, xor a b, shiftR a k]
  where
    (q, r) = quotRem a b
    (d, m) = divMod a b

main :: IO ()
main = do
  print (length rows)
  mapM_ (\row -> case wrong (words row) of { [] -> return (); ops' -> putStrLn (unwords ops' ++ ": " ++ take 200 row) }) rows
