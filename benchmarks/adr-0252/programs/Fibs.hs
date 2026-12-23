module Main where
f :: Int -> Int
f k = let fibs = k : 1 : zipWith (+) fibs (tail fibs) in fibs !! 20
{-# NOINLINE f #-}
go :: Int -> Int -> Int
go 0 s = s
go k s = let { t = s + f k `mod` 7 } in t `seq` go (k - 1) t
main :: IO ()
main = print (go 50000 0)
