data V = V Int Int
norm :: V -> Int
norm (V a b) = a * 3 + b
{-# NOINLINE norm #-}
f :: Int -> Int
f 0 = 0
f n = let v = V n (n + 1); r = f (n - 1) in r `seq` (norm v + r) `mod` 1000003
g :: Int -> (Int, Int)
g 0 = (0, 1)
g n = case g (n - 1) of (a, b) -> let w = V a b in (norm w `mod` 1009, (b + n) `mod` 1013)
main :: IO ()
main = print (f 100000) >> print (g 100000)
