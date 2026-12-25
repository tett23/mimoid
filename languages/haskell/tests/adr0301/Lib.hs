module Lib (sumTo, asking, boom, nested) where

import System.Directory (doesFileExist)
import System.IO.Unsafe (unsafePerformIO)

sumTo :: Int -> Int
sumTo n = if n == 0 then 0 else mod (n + sumTo (n - 1)) 1000003

-- Asks the host at the bottom of the recursion.
asking :: Int -> Int
asking n
  | n == 0 = if unsafePerformIO (doesFileExist "mimoid-adr0301") then 1 else 0
  | otherwise = mod (n + asking (n - 1)) 1000003

boom :: Int -> Int
boom n = if n == 0 then error "boom" else 1 + boom (n - 1)

-- One closure call inside another for every element.
nested :: Int -> Int
nested n = foldr (\x k a -> mod (x + k a) 1000003) id [1 .. n] 0
