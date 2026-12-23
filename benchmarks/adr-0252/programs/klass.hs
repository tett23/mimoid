module Main where
-- functions that take their class dictionaries as arguments
class Shape s where
  area :: s -> Int
  scale :: Int -> s -> s
data Sq = Sq Int
data Re = Re Int Int
instance Shape Sq where
  area (Sq a) = a * a
  scale k (Sq a) = Sq (k * a `mod` 101)
instance Shape Re where
  area (Re a b) = a * b
  scale k (Re a b) = Re (k * a `mod` 101) (k * b `mod` 103)
instance (Shape a, Shape b) => Shape (Either a b) where
  area (Left a) = area a
  area (Right b) = area b + 1
  scale k (Left a) = Left (scale (k + 1) a)
  scale k (Right b) = Right (scale k b)
run :: Shape s => Int -> [s] -> Int -> Int
run 0 _ acc = acc
run n xs acc = let a = sum (map area xs) in a `seq` run (n - 1) (map (scale (n `mod` 7 + 1)) xs) ((acc + a) `mod` 1000003)
{-# NOINLINE run #-}
main :: IO ()
main = do
  print (run 2000 ([Left (Sq i) | i <- [1 .. 10]] ++ [Right (Re i (i + 1)) | i <- [1 .. 10]]) 0)
  print (run 2000 [Sq i | i <- [1 .. 20]] 0)
