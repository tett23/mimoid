{-# LANGUAGE HexFloatLiterals, NumericUnderscores #-}
module Main where

import Data.Ratio

poly :: Fractional a => a
poly = 1.00000005960464477539062500000001

half :: (Eq a, Fractional a) => a -> String
half 0.5 = "half"
half (-0.25) = "minus quarter"
half 3 = "three"
half _ = "other"

main :: IO ()
main = do
  print (1.0e-2 :: Rational, 1.5e3 :: Rational, 123456789012345678901234567890.5 :: Rational)
  print (poly :: Float, poly :: Double, poly :: Rational)
  putStrLn (case (0.5 :: Rational) of { 0.5 -> "half"; _ -> "other" })
  putStrLn (unwords [half (0.5 :: Rational), half (-0.25 :: Double), half (3 :: Float), half (3 :: Rational), half (1 % 3 :: Rational)])
  print [-0.5, -7, -0.0, 0.0, 1_0.2_5 :: Rational]
  print [0x1.8p1, 0x0.1p-4, -0x1p70 :: Rational]
  print [1e30, 2.50e-3, 0.00e5, 12.5e1 :: Rational]
