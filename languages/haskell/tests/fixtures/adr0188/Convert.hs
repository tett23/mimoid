module Main where

import Data.Int
import Data.Ratio
import Data.Word

main :: IO ()
main = do
  print (toRational (0.1 :: Double), toRational (0.1 :: Float))
  print (toRational (1 / 0 :: Double) == 2 ^ (1024 :: Int), toRational (-0.0 :: Double))
  print (toRational (-1 / 0 :: Float) == negate (2 ^ (128 :: Int)), toRational (5.0e-324 :: Double) == 2 ^^ (-1074 :: Int))
  print (toRational (maxBound :: Word64), toRational (minBound :: Int), toRational (-3 :: Int8))
  print (toRational (-6.0 :: Double), toRational (1.0e22 :: Double), toRational (0.75 :: Double))
  print (fromRational (1/3) :: Double, fromRational (1/3) :: Float)
  print (fromRational 9007199254740993 :: Double, fromRational (9007199254740993 + 10 ^^ (-30 :: Int)) :: Double)
  print (fromRational (1 + 2 ^^ (-24 :: Int) + 2 ^^ (-60 :: Int)) :: Float)
  print (map fromRational
    [2 ^^ (-1075 :: Int), 3 * 2 ^^ (-1076 :: Int), negate (2 ^^ (-1080 :: Int)), 2 ^ (1024 :: Int)] :: [Double])
  print (map fromRational [2 ^^ (-150 :: Int), 3 * 2 ^^ (-151 :: Int), 2 ^ (128 :: Int), -1 % 3] :: [Float])
