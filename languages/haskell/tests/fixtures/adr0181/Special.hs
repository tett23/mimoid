module Main where

import GHC.Float

functions :: Floating a => [a -> a]
functions =
  [ exp, log, sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, asinh, acosh, atanh, sqrt
  , log1p, expm1, log1pexp, log1mexp ]

arguments, powers :: [Double]
arguments = [0, -0.0, 1, -1, 1 / 0, -(1 / 0), 0 / 0, 2, -2, 0.5, -0.5, 1.0e300, -1.0e300, 5.0e-324, -5.0e-324]
powers = arguments ++ [3, -3, 0.1, 9007199254740993, 1.0e-300]

-- The values that every implementation agrees on, and `x` for the others.
special :: Double -> String
special x
  | isNaN x || isInfinite x || x == 0 || abs x == 1 || abs x == 0.5 || abs x == 2 = show x
  | otherwise = "x"

floats :: [Float]
floats = [0, -0.0, 1, -1, 1 / 0, -(1 / 0), 0 / 0, 0.1, -0.7, 3.5, 1.0e-40, 88.7, -100, 3.0e38]

sameBits :: Float -> Float -> Bool
sameBits x y = castFloatToWord32 x == castFloatToWord32 y || isNaN x && isNaN y

main :: IO ()
main = do
  print [exp 1, exp 709.782712893384, exp (-745) :: Double]
  print [3 ** 2, (-2) ** 3, (-0.0) ** (-1), 1 ** (0 / 0) :: Double]
  print [sin 3.141592653589793, sin 1.0e22, cos 1.0e300 :: Double]
  print [119428835 ** 2, 220933 ** 3 :: Double]
  print [0.9999999999999999 ** 0.5, 1.0000000000000002 ** 2.5 :: Double]
  print [exp (2 ** (-53)), cosh (2 ** (-26)), exp 49.46559699613996, atan 0.5 :: Double]
  print (134217729 * 134217727 - 18014398509481984 :: Double)
  print [x * y - 18014398509481984 | x <- [134217729], y <- [134217727 :: Double]]
  print [sinh 710, tanh 710, sinh 1.0e-300, asinh (-8.763152437036118e59) :: Double]
  print [log (1 / 0), logBase 2 (1 / 0), atanh 1, acosh 0.5 :: Double]
  print [sin (-0.0), signum (-0.0), signum (0 / 0) :: Double]
  mapM_ (\f -> putStrLn (unwords (map (special . f) arguments))) functions
  mapM_ (\x -> putStrLn (unwords [special (x ** y) | y <- powers])) powers
  mapM_ (\x -> putStrLn (unwords [special (logBase x y) | y <- arguments])) arguments
  -- A Float gets the rounded value of the Double (ADR 0181, I2).
  print (and [sameBits (f x) (double2Float (g (float2Double x))) | (f, g) <- zip (take 17 functions) functions, x <- floats])
