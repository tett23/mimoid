module Main where
f :: Int -> Int
f k = sum (take 10 as)
  where as = k : map (+ 1) bs
        bs = (k + 1) : map (* 2) as
{-# NOINLINE f #-}
go :: Int -> Int -> Int
go 0 s = s
go k s = let { t = (s + f k) `mod` 1000003 } in t `seq` go (k - 1) t
main :: IO ()
main = print (go 50000 0)
