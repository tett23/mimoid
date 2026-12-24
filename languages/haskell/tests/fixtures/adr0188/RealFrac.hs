module Main where

import Data.Int
import Data.Word

main :: IO ()
main = do
  print (map round [0.5, 1.5, 2.5, -0.5, -1.5, 7/3 :: Rational] :: [Int])
  print (truncate (-2.5 :: Rational) :: Int, floor (-2.5 :: Rational) :: Int, ceiling (-2.5 :: Rational) :: Int)
  print (properFraction (-7/2 :: Rational) :: (Integer, Rational))
  print (map truncate [1.0e20, -2.7, 0 / 0, 1 / 0 :: Double] :: [Int])
  print (map floor [-2.5, 1.0e20, -0.5 :: Double] :: [Integer])
  print (map properFraction [-2.75, -0.5, -0.0, 1 / 0 :: Double] :: [(Int, Double)])
  print (map ceiling [-2.5, 2.5, 1.0e20, -0.5, 4.0e18, -4.7e18 :: Double] :: [Integer])
  print (map round [2.5, 3.5, -2.5, 1.0e30, 0.49999999999999994, 4.5e15 :: Double] :: [Integer])
  print (map truncate [1 / 0, -1 / 0 :: Double] :: [Integer])
  print (map truncate [1 / 0, -1 / 0, 1.0e20, -2.7 :: Float] :: [Integer])
  print (map round [300.5, -129.5 :: Double] :: [Int8], map floor [300.5, -1.5 :: Float] :: [Word8])
  print (map properFraction [-2.75, 1.0e30, -0.5 :: Float] :: [(Integer, Float)])
