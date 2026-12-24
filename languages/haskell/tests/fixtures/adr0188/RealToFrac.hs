module Main where

import Data.Ratio

toF :: (Real a, Fractional b) => a -> b
toF x = realToFrac x

main :: IO ()
main = do
  print (realToFrac (0.1 :: Float) :: Double, realToFrac (1152921573326323713 :: Int) :: Float)
  print (toF (0.1 :: Float) :: Double, toF (1152921573326323713 :: Int) :: Float)
  print (toF (0.1 :: Double) :: Rational, toF (1 % 3 :: Rational) :: Double, toF (0.1 :: Double) :: Float)
