module Main where

import GHC.Float
import Numeric

nan, inf :: Double
nan = 0 / 0
inf = 1 / 0

ds :: [Double]
ds = [0, -0.0, 1, -1.5, 2.5, 5.0e-324, -2.2250738585072014e-308, 1.7976931348623157e308, inf, -inf, nan, 9.223372036854775808e18, 1.0e19, -1.0e19, 9007199254740993, 0.1, 123.456, 1.0e7, 9999999, 0.05]

fs :: [Float]
fs = [0, -0.0, 1, -1.5, 2.5, 1.0e-45, -1.1754944e-38, 3.4028235e38, inf', -inf', nan', 1.0e19, 16777217, 0.1, 123.456, 1.0e-40]
  where inf' = 1 / 0
        nan' = 0 / 0

main :: IO ()
main = do
  mapM_ digits ds
  mapM_ digits [float2Double x | x <- fs]
  mapM_ digits [0.5, 1.5, -0.004, 1.005, 1.0e21, 9.99, 212.21, 0.95, 0.99999, 99.95, 5.0e-3, 0.0625]
  print [(floatToDigits b x) | b <- [2, 3, 7, 10, 16, 36], x <- [0, 1, 0.1, 123.456, 1.0e300, 5.0e-324, 255 :: Double]]
  putStrLn (showSignedFloat showFloat 7 (-1.5 :: Double) (showSignedFloat showFloat 6 (-1.5 :: Double) ""))

digits :: Double -> IO ()
digits x = putStrLn (unwords ([f d x "" | f <- [showEFloat, showFFloat, showGFloat, showFFloatAlt, showGFloatAlt], d <- [Nothing, Just (-1), Just 0, Just 1, Just 2, Just 5, Just 20], abs x < 1.0e22 || isNaN x || isInfinite x] ++ [showFloat x "", showHFloat x "", showHFloat (double2Float x) "", show x, show (double2Float x)]))
