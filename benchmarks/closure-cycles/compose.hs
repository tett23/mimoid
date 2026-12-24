-- Functions composed with `(.)`, called a million times.
module Main where
f :: Int -> Int
f = (\x -> x + 1) . (\x -> x * 3) . (\x -> x - 2)
go :: Int -> Int -> Int
go n acc = if n == 0 then acc else acc `seq` go (n - 1) ((f . f) n - n + acc `mod` 7)
main :: IO ()
main = print (go 1000000 0)
