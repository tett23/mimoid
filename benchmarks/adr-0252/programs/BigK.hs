module Main where
import Data.Array
-- a cyclic list whose element points to one live array of n small integers
f :: Array Int Int -> Int -> Int
f big k = let xs = (k, big) : xs in case head (drop 2 xs) of { (a, b) -> a + b ! 5 }
{-# NOINLINE f #-}
go :: Array Int Int -> Int -> Int -> Int
go _ 0 s = s
go big k s = let { t = s + f big k } in t `seq` go big (k - 1) t
main :: IO ()
main = let big = listArray (0, 999999) [0 .. 999999] in print (go big 100000 0) >> print (big ! 77)
