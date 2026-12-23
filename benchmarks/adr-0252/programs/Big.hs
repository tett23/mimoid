module Main where
-- worst case: small cyclic values that hold a large live list
sumL :: [Int] -> Int -> Int
sumL [] a = a
sumL (x : xs) a = let { b = a + x } in b `seq` sumL xs b
f :: [Int] -> Int -> Int
f big k = let xs = (k, big) : xs in case drop 2 xs of { ((a, b) : _) -> a + head b; [] -> 0 }
{-# NOINLINE f #-}
go :: [Int] -> Int -> Int -> Int
go big 0 s = s + sumL big 0
go big k s = let { t = s + f big k } in t `seq` go big (k - 1) t
main :: IO ()
main = do
  let big = [1 .. 300000] :: [Int]
  print (sumL big 0)
  print (go big 300000 0)
