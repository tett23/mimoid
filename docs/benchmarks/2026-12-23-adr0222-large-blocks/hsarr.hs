module M (run) where
import Data.Array
go :: Int -> Int -> Int
go 0 acc = acc
go n acc = go (n - 1) (acc + (listArray (0, 63) (replicate 64 n) ! 7))
run :: Int -> Int
run n = go n 0
