module Main where

import Data.Ratio

parts :: Rational -> (Integer, Integer)
parts x = (numerator x, denominator x)

narrow :: Ratio Int -> (Int, Int)
narrow x = (numerator x, denominator x)

values :: [Rational]
values = [2 / 3, -3 / 4, 5, 7 / 12, -5 / 18, 1 / 65536]

main :: IO ()
main = do
  print [3 % 6, 3 % (-6), (-3) % 6, 0 % (-5), 7 % 1 :: Rational]
  print (numerator (-0.75 :: Rational), denominator (-0.75 :: Rational))
  print (sum [1/3, 1/6, 1/2] :: Rational, product [2/3, 3/4] :: Rational)
  mapM_ (print . parts) [x `op` y | x <- values, y <- values, op <- [(+), (-), (*), (/)]]
  mapM_ (print . parts) (concat [[recip x, negate x, abs x, signum x, x ^ (3 :: Int), x ^^ (-2 :: Int)] | x <- values])
  mapM_ (print . narrow) [x `op` y | x <- map fromRational values, y <- map fromRational values, op <- [(+), (-), (*), (/)]]
