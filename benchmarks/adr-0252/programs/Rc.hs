module Main where
import qualified Data.Map as M
-- hot path of dup and drop, without a cycle
data E = N Int | A E E | M E E | V
ev :: Int -> E -> Int
ev _ (N n) = n
ev v V = v
ev v (A a b) = ev v a + ev v b
ev v (M a b) = (ev v a * ev v b) `mod` 65521
d :: E -> E
d (N _) = N 0
d V = N 1
d (A a b) = A (d a) (d b)
d (M a b) = A (M (d a) b) (M a (d b))
mk :: Int -> E
mk 0 = V
mk n = if even n then A (mk (n - 1)) (N n) else M (mk (n - 1)) (A V (N n))
go :: Int -> Int -> Int
go 0 s = s
go k s = let { t = (s + ev k (d (mk 40))) `mod` 1000003 } in t `seq` go (k - 1) t
main :: IO ()
main = print (go 3000 0)
