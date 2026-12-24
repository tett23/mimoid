module Main where

import Data.Ratio

big :: Int
big = 2 ^ (62 :: Int) + 5

main :: IO ()
main = do
  print (0.1 + 0.2 == (0.3 :: Rational), recip (-2/3) :: Rational, (2/3) ^ (5 :: Int) :: Rational)
  print (maxBound % 3 + 1 % 2 :: Ratio Int)
  print (10 ^^ (-2 :: Int) :: Rational, 10 ^^ (-23 :: Int) :: Double, 0 ^^ (-1 :: Int) :: Double)
  let small = negate big % maxBound :: Ratio Int
      large = big % maxBound :: Ratio Int
  print [round small, ceiling small, floor small, truncate small :: Int]
  print [round large, ceiling large, floor large, truncate large :: Int]
  print (approxRational (3.14159 :: Double) 0.001, approxRational (-3.14159 :: Double) 0.001)
  print (approxRational (0.001 :: Double) 0.01, approxRational (5 % 7 :: Rational) (1 % 20))
  print (abs (-3 % 4) :: Rational, signum (-3 % 4) :: Rational, negate (3 % 4) :: Rational)
  print (fromRational (-7 % 2) :: Ratio Int, truncate (7 % 2 :: Ratio Int) :: Integer)
