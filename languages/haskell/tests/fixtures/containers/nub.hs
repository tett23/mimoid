module Main where

import Data.Containers.ListUtils

main :: IO ()
main = do
  print (nubOrd [3, 1, 3, 2, 1 :: Int], nubOrd "mississippi")
  print (nubOrdOn (`mod` 3) [1 .. 9 :: Int], nubInt [2, 2, 1], nubIntOn negate [1, 1, 2])
  print (take 4 (nubOrd [1 :: Int ..]))
  print (take 1 (nubOrd (1 : error "forced")) :: [Int])
