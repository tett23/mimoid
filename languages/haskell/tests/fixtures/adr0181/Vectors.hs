{-# LANGUAGE OverloadedStrings #-}
-- tests/adr0181.rs adds the table.
module Main where

import Data.Char (digitToInt)
import Data.Text (Text)
import qualified Data.Text as T
import GHC.Float

parse :: String -> Double
parse s = castWord64ToDouble (foldl (\a c -> a * 16 + fromIntegral (digitToInt c)) 0 s)

unary :: String -> Maybe (Double -> Double)
unary n = case n of
  "exp" -> Just exp
  "expm1" -> Just expm1
  "log" -> Just log
  "log1p" -> Just log1p
  "sin" -> Just sin
  "cos" -> Just cos
  "tan" -> Just tan
  "asin" -> Just asin
  "acos" -> Just acos
  "atan" -> Just atan
  "sinh" -> Just sinh
  "cosh" -> Just cosh
  "tanh" -> Just tanh
  "asinh" -> Just asinh
  "acosh" -> Just acosh
  "atanh" -> Just atanh
  _ -> Nothing

line :: String -> [String]
line l = case words l of
  [f, a, b] | Just g <- unary f -> check l (g (parse a)) (parse b)
  ["**", a, b, c] -> check l (parse a ** parse b) (parse c)
  _ -> ["bad " ++ l]

check :: String -> Double -> Double -> [String]
check l r e
  | castDoubleToWord64 r == castDoubleToWord64 e || isNaN r && isNaN e = []
  | otherwise = [l ++ " got " ++ show r ++ " not " ++ show e]

main :: IO ()
main = do
  let ls = map T.unpack (T.lines table)
      bad = concatMap line ls
  mapM_ putStrLn (take 40 bad)
  print (length ls, length bad)
