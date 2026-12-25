data P = P Int Double
walk :: Int -> Double -> [Int] -> P -> (Int, Double, Int)
walk 0 d xs (P a b) = (a, b + d, length xs)
walk n d xs p@(P a b) =
  let q = P (a + n) (b * 0.5 + d)
      (i, e, l) = walk (n - 1) (d + 0.25) (n : take 2 xs) q
      P c f = p
   in i `seq` (i + c `mod` 7 + length xs, e + d / 3 + f, l + a `mod` 3)
sumD :: Int -> Double -> Double
sumD 0 x = x
sumD n x = x / 2 + sumD (n - 1) (x + 1)
main :: IO ()
main = do
  print (walk 100000 1.5 [1, 2, 3] (P 0 0))
  print (sumD 100000 0.5)
