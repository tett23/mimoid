module Main where

import GHC.Float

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
  print [castDoubleToWord64 x | x <- ds, not (isNaN x)]
  print [castFloatToWord32 x | x <- fs, not (isNaN x)]
  print [castWord32ToFloat w | w <- [0, 1, 0x80000001, 0x7fffff, 0x800000, 0x3fc00000, 0xbfc00000, 0x7f7fffff, 0x7f800000, 0xff800000, 0x7fc00000]]
  print [castWord64ToDouble w | w <- [0, 1, 0x8000000000000000, 0x7ff0000000000000, 0x3ff8000000000000, 0x7fefffffffffffff]]
  print (float2Double 0.1)
  print (double2Float 0.1)
  print (int2Double 3)
  print (double2Int 3.7)
  print (int2Float 16777217)
  print (float2Int (-2.5))
