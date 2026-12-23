module Main where
-- one cyclic value whose dead part is a chain of 1,000,000 cells
f :: Int -> Int
f n = let { xs = build n xs } in len xs 0
build :: Int -> [Int] -> [Int]
build 0 r = [0]
build n r = n : tl n r
tl :: Int -> [Int] -> [Int]
tl n r = if n < 0 then r else build (n - 1) r
len :: [Int] -> Int -> Int
len [] a = a
len (_ : t) a = let { b = a + 1 } in b `seq` len t b
{-# NOINLINE f #-}
main :: IO ()
main = do
  print (f 1000000)
  print (f 1000000 + 1)
